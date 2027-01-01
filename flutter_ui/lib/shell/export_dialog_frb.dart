// The export dialog, rebuilt to its drawing.
//
// **The shape is the approved drawing's.** A frame of 640: a kicker title
// strip naming the composition, a row of section tabs, the preset strip
// (a preset sets and saves every section, so it is chrome over the whole page
// rather than a row inside Output, and *Set as default* there remembers the
// preset in force between sessions), and a body of titled groups — Output,
// Composition, Time, Picture, Colour, Audio, Metadata — whose rows are a label
// in a fixed column with the control beside it, two to a line where the rows
// are short. The footer states the facts (frames, length, size, rate, an
// estimate of the file) and carries the two actions: *Add to queue* outlined,
// and EXPORT, the single filled action.
//
// **One page, and the tabs say where you are.** The dialog is a single
// scrolling page rather than six of them: the tab strip follows the section
// last touched or scrolled to, and clicking a tab scrolls its section into
// view when it is not fully visible and lights its box for a moment. A
// settings dialog where the same file's picture and sound are on different
// pages hides half of what an export is from the person deciding it.
//
// **Every field defaults to the truth rather than to a number.** The frame rate
// starts as the composition's own; the span starts as the work area when one is
// set and the whole comp when not — the values a user would have typed anyway,
// already typed.
//
// **The engine decides what a file can hold.** Every format carries a
// capability row, and a control the chosen format cannot honour is drawn
// **disabled** rather than left out or left live.
//
// **Nothing here crosses the bridge in `build`.** The capability row, the
// refusal, the crop and the bitrate are all the engine's answers, and all four
// are recomputed in `_edit` — the one place a field changes — so a rebuild
// costs nothing (the standing rebuild-path rule).

import 'dart:async';
import 'dart:io' show Directory, File;
import 'dart:math' show max, min;
import 'dart:typed_data';

import 'package:flutter/foundation.dart' show kIsWeb;
import 'package:flutter/services.dart'
    show
        Clipboard,
        ClipboardData,
        HardwareKeyboard,
        KeyDownEvent,
        KeyEvent,
        LogicalKeyboardKey;
import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/src/rust/api/colour.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/export.dart';
import 'package:lumit_flutter/src/rust/api/export/check.dart';
import 'package:lumit_flutter/src/rust/api/export/files.dart';
import 'package:lumit_flutter/src/rust/api/export/forecast.dart';
import 'package:lumit_flutter/src/rust/api/export/opens.dart';
import 'package:lumit_flutter/src/rust/api/export/session.dart';
import 'package:lumit_flutter/src/rust/api/export/strip.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart'
    show BridgeLayerKind, BridgeLayerSwitch;
import 'package:lumit_flutter/src/rust/api/mixer.dart' show BridgeLoudnessTarget;
import 'package:lumit_flutter/src/rust/api/project.dart';
import 'package:lumit_flutter/src/rust/api/remote.dart';
import 'package:lumit_flutter/src/rust/api/share.dart';
import 'package:lumit_flutter/src/rust/api/shell.dart' show revealInFolder;
import 'package:provider/provider.dart';

import '../icons/lumit_icon.dart' as glyph;
import '../icons/lumit_icons.dart';
import '../l10n/strings.dart';
import '../main.dart';
import '../panels/loudness_commands.dart'
    show loudnessPresets, loudnessTargetLabel, presetTruePeakDb;
import '../panels/project_row_frb.dart' show relinkFootage;
import '../panels/timeline_extras_frb.dart'
    show Segment, SegmentOption, showMenuAt;
import '../state/file_dialogs.dart';
import '../state/comp_time.dart' as clock;
import '../state/group_clock.dart' show FloorNear, clockOf;
import '../state/keymap.dart' show chordLabel;
import '../state/remote_exports_frb.dart' show remoteAwayWords;
import '../state/timecode.dart';
import '../theme/theme.dart';
import '../widgets/controls.dart';
import '../widgets/middle_ellipsis.dart';
import 'comp_settings_frb.dart' show RateField;
import 'dialog_frame.dart';
import 'export_presets.dart';
import '../state/dock.dart' show Panel, WorkspacePreset;
import '../state/export_plan.dart';
import '../state/export_session.dart';
import '../state/preset_export.dart' show presetFor;
import '../state/workspace.dart' show Workspace;
import 'export_ending.dart';
import 'export_files.dart';
import 'export_queue_frb.dart' show exportLeftAlone, fileSize;
import 'export_queue_rows.dart' show exportHaltedWhy, exportTook;
import 'settings_window_frb.dart';
import 'status_line_frb.dart';

part 'export_rows.dart';
part 'export_formats.dart';
part 'export_format_boxes.dart';
part 'export_also.dart';
part 'export_checks.dart';
part 'export_footer.dart';

const double exportDialogWidth = 640;

/// The label column and the gap after it, and a row's own height — the
/// drawing's own, which are not the New composition dialog's. Each drawing
/// measures itself.
const double exportLabelColumn = 100;
const double exportRowGap = 10;
const double exportRowHeight = 28;

/// The label column of the **right** column of a paired row. The value box
/// always fits and the right column stays aligned, so its controls extend
/// **left** into the label: 78 for the label, 195 for the control.
const double exportLabelColumnPaired = 78;

const EdgeInsets exportBodyPadding = EdgeInsets.fromLTRB(14, 10, 14, 12);
const double exportColumnGap = 20;

const double exportChromeHeight = 116;

const double exportButtonWidth = 72;
const double exportNumberWell = 56;
const double exportSizeWell = 64;

/// The three destination policies the export defaults store knows, by the
/// engine's own names. Here rather than in the Settings window because the
/// dialogue is what *acts* on them and Settings only sets them, and two places
/// spelling `"project"` differently would seed the wrong folder in silence.
const String exportDestinationAsk = 'ask';
const String exportDestinationProject = 'project';
const String exportDestinationFolder = 'folder';

/// The folder the export defaults write to, or empty when they ask each time
/// or the project has never been saved.
String exportDefaultFolder(BridgeExportDefaults defaults,
    {String? projectPath}) {
  final cut = projectPath?.lastIndexOf(RegExp(r'[/\\]')) ?? -1;
  return switch (defaults.destination) {
    exportDestinationFolder => defaults.folder,
    exportDestinationProject when cut > 0 => projectPath!.substring(0, cut),
    _ => '',
  };
}

/// Where the export defaults put a file of [codec] made with [preset] from a
/// composition called [compName], or null when they ask each time.
///
/// *Beside the project* is null too when the project at [projectPath] has never
/// been saved and so has no folder to be beside: a policy that cannot be
/// honoured is not a reason to invent a folder. The engine builds the name,
/// since the template's tokens are its own.
String? exportDefaultPath(BridgeExportDefaults defaults,
    {required String preset,
    required String compName,
    required String codec,
    String? projectPath}) {
  final folder = exportDefaultFolder(defaults, projectPath: projectPath);
  if (folder.isEmpty) return null;
  final name = exportDefaultName(
    preset: preset,
    compName: compName,
    template: defaults.filenameTemplate,
  );
  if (name.isEmpty) return null;
  final extension = exportEnding(codec);
  // In the separator the folder itself is written with: a Windows folder
  // keeps its backslashes.
  final file = name.replaceFirst(RegExp(r'\.[A-Za-z0-9]+$'), '.$extension');
  if (folder.endsWith('/') || folder.endsWith('\\')) return '$folder$file';
  return '$folder${folder.contains('\\') ? '\\' : '/'}$file';
}

/// The tokens a filename template may carry — the exporter's own, and the
/// whole list: it substitutes these three and nothing else. Syntax rather than
/// prose, which is why they are spelled here and not in the arb: a translated
/// `{comp}` would stop being a token.
const String exportTokenComp = '{comp}';
const String exportTokenDate = '{date}';

/// A crop inset's well — four of them and their T · L · B · R marks fit the
/// row beside the region tick and the final-size reading.
const double exportCropWell = 40;

const double exportLoudnessWell = 76;

const double exportAudioSourceWidth = 110;
const double exportAudioRateWidth = 90;
const double exportAudioDepthWidth = 100;
const double exportAudioLayoutWidth = 80;
const double exportAudioBitRateWidth = 90;

/// A field-of-one's-own's **name** well in the Metadata section, standing in
/// the room the classic rows give their label: the key is FFmpeg's own word,
/// typed, and it sits where the eye already looks for the name of a row.
const double exportMetadataNameWidth = exportLabelColumn;

/// The AAC rates offered, bits per second. 320 leads because it is the
/// delivery-preset rate (docs/06 §7.5); the rest are the customary steps down.
const List<int> _audioRates = [320000, 256000, 192000, 128000];

/// What the export writes. *Still* is not here and will not be: a still is an
/// image sequence of one frame, which the span already says.
enum ExportOutputType {
  video,
  imageSequence,
  audioOnly,
  still,
  stems,
  captions
}

enum ExportSection { composition, time, picture, colour, audio, metadata }

/// Which folds stand open. For the session, not the window: somebody who works
/// in Audio finds it where they left it.
final Set<ExportSection> exportOpenSections = {};

typedef _Span = ExportSpan;

/// The other computer last chosen to export on in this run of Lumit, which
/// Export on another computer… opens on.
String? exportLastComputer;

/// One field written into the container, in the order the section lists them.
/// The five classic fields are prefilled with their own names; a field of one's
/// own carries its key in a well of its own, because the key is FFmpeg's word
/// and not a translatable one.
///
/// [name] is the editor for the key of a field of one's own, and it is null for
/// the five classics, whose keys are the standard's and not ours to change.
class _MetaField {
  final String? fixedKey;
  final String? label;

  final TextEditingController? name;

  final TextEditingController value;

  _MetaField(String key, this.label, String initial)
      : fixedKey = key,
        name = null,
        value = TextEditingController(text: initial);

  _MetaField.own(String key)
      : fixedKey = null,
        label = null,
        name = TextEditingController(text: key),
        value = TextEditingController(text: '');

  /// What goes into the container. Trimmed, because a key with a space either
  /// side of it is a different key to FFmpeg and to nobody else.
  String get key => (fixedKey ?? name?.text ?? '').trim();

  void dispose() {
    name?.dispose();
    value.dispose();
  }
}

/// The classic fields, in the order docs/06 §7.4 lists them — FFmpeg's own
/// keys, because our own words here would write a field nothing reads.
List<(String, String)> get _standardMetadata => [
      ('title', l10n.metadataTitle),
      ('artist', l10n.metadataAuthor),
      ('copyright', l10n.metadataCopyright),
      ('comment', l10n.metadataComment),
      ('creation_time', l10n.metadataCreated),
    ];

class ExportSettingsPanel extends StatelessWidget {
  const ExportSettingsPanel({super.key});

  @override
  Widget build(BuildContext context) {
    final comp = context.select<LumitUiState, CompositionReference?>((ui) => ui.selectedComp);
    if (comp == null) return const SizedBox.shrink();
    final ui = context.read<LumitUiState>();
    final session = ui.exportSession;
    return ListenableBuilder(
      listenable: Listenable.merge([session.target, session.opened]),
      builder: (context, _) {
        final queued = session.opened.value;
        final target = queued == null ? session.target.value : null;
        final request = target?.comp == comp ? target : null;
        final range = ui.activeCutTimeSelection;
        final list =
            kIsWeb || queued != null ? null : session.listOf(comp);
        final fresh = list == null || list.asked != request;
        Widget settings([Widget? above]) => ExportSettingsBody(
          above: above,
          key: ValueKey((comp, queued, list?.open, request)),
          list: list,
          file: list?.open,
          asked: request,
          host: ui,
          comp: comp,
          project: context.read<LumitState>().project,
          colour: ui.colourSummary,
          picker: null,
          region: ui.regionOfInterest,
          cut: request?.cut ?? false,
          selection: (fresh ? request?.timeRange : null) ??
              (range == null ? null : (start: range.start, end: range.end)),
          queued: queued,
          on: fresh ? request?.on : null,
          onClose: () {
            if (session.opened.value == queued) session.pickComposition();
          },
        );
        return Listener(
          onPointerDown: (_) => session.pickSettings(),
          child: list == null
              ? settings()
              : LayoutBuilder(
                  builder: (context, box) {
                    final short = box.maxHeight < exportFilesShort;
                    final files = ExportFiles(
                        key: GlobalObjectKey(list), list: list, ui: ui);
                    final below = ListenableBuilder(
                      listenable: list,
                      builder: (context, _) => settings(short ? files : null),
                    );
                    return short
                        ? below
                        : Column(
                            crossAxisAlignment: CrossAxisAlignment.stretch,
                            children: [
                              ConstrainedBox(
                                constraints: BoxConstraints(
                                    maxHeight: max(
                                        exportFilesLeast, box.maxHeight * 0.4)),
                                child: files,
                              ),
                              Expanded(child: below),
                            ],
                          );
                  },
                ),
        );
      },
    );
  }
}

class ExportSettingsBody extends StatefulWidget {
  final LumitUiState? host;
  final CompositionReference comp;

  /// The project, for the one colour question only it can answer: whether a
  /// named space can actually be delivered right now. Null where the dialog
  /// was raised without one, which leaves the config section off.
  final ProjectReference? project;

  final BridgeColourSummary colour;
  final Future<String?> Function()? picker;
  final List<double>? region;
  final bool cut;
  final ({int start, int end})? selection;

  /// The queue item being changed, when the dialogue was opened from its row
  /// in the queue. It opens on that item's settings and saves back to it.
  final int? queued;

  /// Where it opens set to export: another computer's id, or `*` for any
  /// free one. Null for this computer.
  final String? on;
  final ExportList? list;
  final ExportFile? file;
  final Widget? above;
  final Object? asked;
  final VoidCallback onClose;

  const ExportSettingsBody({
    super.key,
    this.host,
    required this.comp,
    required this.project,
    required this.colour,
    required this.picker,
    required this.region,
    required this.cut,
    required this.selection,
    this.queued,
    this.on,
    this.list,
    this.file,
    this.above,
    this.asked,
    required this.onClose,
  });

  @override
  State<ExportSettingsBody> createState() => _ExportDialogState();
}

class _ExportDialogState extends State<ExportSettingsBody>
    implements ExportPage {
  final ScrollController _scroll = ScrollController();
  late final bool Function(KeyEvent) _exportKeys = _exportKey;

  String _preset = '';
  bool _asPreset = true;
  List<BridgeExportPresetEntry> _presets = const [];
  bool _naming = false;
  final TextEditingController _presetName = TextEditingController();

  /// The preset the settings came from, kept once they are Custom.
  BridgeExportSpec? _base;

  _Format _format = _formats.first;
  double _bitrate = 0;
  double _peak = 0;
  double _maxSize = 10;
  bool _hasMaxSize = false;
  bool _autoBitrate = true;

  bool _constantBitrate = false;
  double _fps = 60;
  bool _ownRate = false;
  _Span _span = _Span.workArea;
  int _rangeStart = 0;
  int _rangeEnd = 1;
  int _at = 0;
  bool _audio = true;
  int _audioRate = _audioRates.first;

  /// The three sound settings: the rate the mix is written at, the width of
  /// one written sample, and how many channels the file carries. Their
  /// defaults are what every export has always written.
  int _audioSampleRate = 48000;
  int _audioDepth = 16;
  int _audioChannels = 2;

  /// The rates the engine will take — three, and its own list rather than one
  /// repeated here. Read once, because `build` crosses no bridge.
  List<int> _sampleRates = const [48000];

  /// What the mix is brought to: null for off, [_targetPick] for the comp's
  /// loudness target, [_customPick] for [_customLufs], or a preset in LUFS.
  /// [_truePeakDb] is the ceiling it is held under.
  Object? _loudnessPick;
  double _customLufs = loudnessPresets.first;
  double _truePeakDb = presetTruePeakDb;
  static const Object _targetPick = #target;
  static const Object _customPick = #custom;

  bool _stems = false;

  final List<_Also> _also = [];
  List<String> _alsoOffered = const [];
  List<BridgeExportAlso>? _alsoProbe;

  /// The comp's loudness target and whether it has a bus, read once.
  BridgeLoudnessTarget? _compTarget;
  bool _hasBus = false;

  String? _path;

  Object? _over;
  BridgeExportFaults? _faults;
  String? _faultsPath;
  Object? _faultsAsked;
  bool _seeThrough = false;
  BridgeExportForecast? _forecast;
  Timer? _forecastTimer;
  (int, int, bool, bool, bool)? _looked;
  Timer? _lookTimer;
  bool _allChecks = false;
  bool _openFolder = false;
  bool _makeANoise = false;
  String? _refused;

  /// The footage this composition uses that this computer has no original
  /// of, in a shared project. Empty everywhere else.
  List<BridgeFootageLack> _lacking = const [];

  List<String> _unread = const [];

  /// What the export does about [_lacking]: one of the three below, or the
  /// number of the person whose computer does the export instead.
  int _footage = _footageAsItIs;
  static const int _footageAsItIs = -1;
  static const int _footageFrames = -2;
  static const int _footageOriginals = -3;

  /// The footage is on its way, or someone else's computer is exporting,
  /// and this is what the footer says about it meanwhile.
  String? _waiting;
  Timer? _waitTimer;

  /// The account's other computers, and how each stands for this export, as
  /// last read. Empty without Lumit Pro, which leaves the Export on row out.
  List<BridgeComputer> _computers = const [];
  Map<String, BridgeRemoteFit> _fits = const {};

  /// Where the export is done: here (empty), any free computer (`*`), or
  /// another computer by its id. And whether its file stays there.
  String _on = '';
  bool _stays = false;
  Timer? _computersTimer;

  /// The addon [_refused] is about, which is the only refusal with
  /// somewhere to send the reader: the Addons page.
  String? _addon;

  /// The output size: a fraction of the comp's, or the pixels typed into the
  /// Resize row when it is ticked.
  int _divisor = 1;
  bool _resize = false;
  bool _lockAspect = true;
  int _resizeWidth = 1920;
  int _resizeHeight = 1080;
  double _aspect = 1920 / 1080;

  int _quality = 1;
  bool _effects = true;
  bool _honourSolo = true;
  int _depth = 8;
  bool _alphaChannel = false;
  bool _straightAlpha = true;

  /// A GIF's own choices: the dither (0 diffusion, 1 pattern, 2 none), a
  /// palette for each frame, and how many times it plays, 0 for forever.
  int _gifDither = 0;
  bool _gifPalettePerFrame = false;
  int _gifPlays = 0;

  /// Deliver from the proxies rather than the originals, and deliver the guide
  /// layers too. Both are off by default whatever the project is set to: a
  /// proxy switched on to work with is not a picture anybody meant to ship.
  bool _useProxies = false;
  bool _renderGuides = false;
  BridgeCaptionsOut _captions = BridgeCaptionsOut.burn;
  bool _hasCaptions = false;

  /// The Time overrides. Motion blur has three answers — the composition's
  /// own, on for every checked layer, off for all of them — and Retime blend
  /// has two, because Lumit has no comp-wide blending master for a third to
  /// speak to.
  int _motionBlur = 0;
  int _retimeBlend = 0;

  String _resample = 'high';
  bool _fill = false;

  /// The colour space the file is written and tagged in, as the engine's own
  /// stored name. Empty is sRGB / Rec. 709, which is a pass-through.
  String _colourSpace = '';

  /// Why each of the config's spaces cannot be delivered, for the ones that
  /// cannot: disabled, never hidden. Worked out once as the dialog opens — the
  /// config cannot change while it is up, and asking per rebuild would cross
  /// the bridge once per name per frame.
  final Map<String, String> _colourRefused = {};

  int _cropTop = 0;
  int _cropLeft = 0;
  int _cropBottom = 0;
  int _cropRight = 0;
  bool _useRegion = false;

  late final List<_MetaField> _metadata = [
    for (final (key, label) in _standardMetadata) _MetaField(key, label, ''),
  ];

  /// The engine's four answers, read whenever a field changes and never in
  /// `build`.
  BridgeFormatCaps _caps = BridgeFormatCaps(
    video: true,
    audio: true,
    alpha: false,
    depths: Uint32List.fromList(const [8]),
    bitRate: true,
    audioBitRate: true,
    metadata: true,
    audioDepths: Uint32List(0),
    audioRates: Uint32List(0),
    colourSpaces: const [''],
  );
  String _check = '';
  BridgeCrop? _crop;
  int _bitrateBps = 0;

  /// The comp's own facts, read once as the dialog opens — never in `build`,
  /// which must cross no bridge (the standing rebuild-path rule).
  String _compName = '';
  double _compFps = 60;
  int _compFrames = 1;
  bool _automatic = false;
  int _editFrames = 0;
  int get _limit => _editFrames > _compFrames ? _editFrames : _compFrames;
  (int, int)? _region;
  int _compWidth = 1920;
  int _compHeight = 1080;
  int _workStart = 0;
  int _workEnd = 1;
  bool _hasWorkArea = false;
  int _compStart = 0;
  int? _trimmed;
  (int, int)? _inside;
  int _since = 0;

  (int, int) _live((int, int) range) => rangeBy(range, -_since);

  @override
  void initState() {
    super.initState();
    if (widget.list != null) HardwareKeyboard.instance.addHandler(_exportKeys);
    _workspace?.addListener(_codecsAdded);
    try {
      final settings = widget.comp.getSettings();
      _compName = settings.name;
      _resizeWidth = settings.width;
      _resizeHeight = settings.height;
      _aspect = settings.width / settings.height;
      _readTiming();
      _span = _defaultSpan;
      _rangeStart = _workStart;
      _rangeEnd = _workEnd;
      if (widget.selection case final range? when widget.queued == null) {
        if (range.start >= 0 && range.start < _limit && range.end > range.start) {
          _region = (range.start, range.end.clamp(range.start + 1, _limit));
          _span = _Span.region;
        }
      }
      _compTarget = widget.comp.loudnessTarget();
      final layers = widget.host?.model.layersFor(widget.comp) ??
          widget.comp.layerOverview();
      _hasBus = layers.any((entry) => entry.info.kind == BridgeLayerKind.bus);
    } catch (_) {
      // A comp that cannot be read leaves the placeholder defaults; the export
      // itself will refuse with the engine's own words.
    }
    _sampleRates = exportAudioRates().map((r) => r.toInt()).toList();
    // Which of the config's spaces this project can actually deliver. A space
    // whose chain does not bake — a 3D look-up table asked for backwards, say —
    // is listed and dead rather than missing, so the reader is not left
    // hunting for a name they know the config has.
    final project = widget.project;
    if (project != null) {
      for (final space in widget.colour.spaces) {
        try {
          if (!project.canDeliverColourSpace(name: space)) {
            _colourRefused[space] = l10n.tipExportColourSpaceUnavailable;
          }
        } catch (_) {
          _colourRefused[space] = l10n.tipExportColourSpaceUnavailable;
        }
      }
    }
    final queued = widget.queued;
    final spec = queued == null ? null : exportQueueSpec(id: queued);
    _readPresets(spec?.preset);
    // What the last *Set as default* — or Settings ▸ Export — asked for.
    // Read once here: this is the one moment the store is consulted, and
    // `build` crosses no bridge.
    final defaults = exportDefaultsGet();
    final file = widget.file;
    if (file?.preset ?? (file?.codec == null ? null : _presets.first.name)
        case final added?) {
      _applyPreset(added);
      if (_formatOf(file!.codec ?? '') case final format?) {
        _preset = '';
        _format = format;
        _fit();
      }
    } else if (widget.comp.exportOpening() case final opening?) {
      _takeStored(opening.spec,
          exact: true, base: _presetSpec(opening.base));
      _divisor = opening.resolution;
    }
    _at = (file?.at ?? 0).clamp(0, max(0, _limit - 1));
    _seedDestination(defaults);
    _recompute();
    try {
      _lacking = widget.comp.shareLacking();
    } catch (_) {
    }
    _readModels();
    // The frames it reads, where everything can be had from someone: the
    // least to send that still delivers at full quality.
    if (_lacking.isNotEmpty && _lacking.every((l) => l.holders.isNotEmpty)) {
      _footage = _footageFrames;
    }
    try {
      if (widget.queued == null && context.read<LumitUiState>().account.pro) {
        _readComputers();
        final on = widget.on;
        if ((on == '*' && _computers.length > 1) ||
            _computers.any((c) => c.id == on)) {
          _on = on!;
        } else if (on != null && _computers.isNotEmpty) {
          _on = _computers.length > 1 ? '*' : _computers.first.id;
        }
        _watchComputers();
      }
    } catch (_) {
    }
    final item =
        exportQueueList().where((item) => item.id == queued).firstOrNull;
    _failedItem = item?.state is BridgeExportQueueState_Failed;
    _ofRun = item?.group != null;
    final session = widget.host?.exportSession;
    final held = widget.list == null
        ? session?.drafts.remove(queued ?? widget.comp)
        : null;
    if (spec != null && item != null) {
      _reopen(held?.spec ?? spec, held?.path ?? item.path);
    }
    if (held != null) _takeBack(held);
    session?.page = this;
    _openFile();
    widget.host?.cutTimeSelection.addListener(_followRegion);
    widget.host?.model.addListener(_scheduleRefresh);
    if (widget.queued != null) session?.rows.addListener(_followQueued);
  }

  Timer? _refreshTimer;

  _Span get _defaultSpan => _automatic && _editFrames > 0
      ? _Span.edit
      : _hasWorkArea && !widget.cut ? _Span.workArea : _Span.wholeComp;

  List<(String, int, int)> _regions = [];

  void _readTiming() {
      if (widget.host != null) _regions = clock.regionsOf(widget.comp);
      final settings = widget.comp.getSettings();
      _compWidth = settings.width;
      _compHeight = settings.height;
      _compFps = settings.fpsNum / settings.fpsDen;
      if (!_ownRate) _fps = _compFps;
      final now = widget.comp.frameClock();
      final held = widget.queued == null ? now : _clockQueued ?? now;
      if (_trimmed != null) {
        _inside = insideBy(
            _inside, (_rangeStart, _rangeEnd), _compFrames, held.frames);
      }
      _compFrames = held.frames;
      _compStart = held.startFrame;
      _since = now.trimmed - held.trimmed;
      final by = (_trimmed ?? held.trimmed) - held.trimmed;
      _trimmed = held.trimmed;
      if (by != 0) {
        _rangeStart += by;
        _rangeEnd += by;
        _at += by;
        if (_inside case final inside?) _inside = rangeBy(inside, by);
      }
      _hasCaptions = widget.comp.hasCaptions();
      _hasWorkArea = false;
      final (automatic, frames) = widget.comp.durationInfo();
      _automatic = automatic;
      _editFrames = frames;
      final area = widget.comp.getWorkArea();
      _workStart = 0;
      _workEnd = _compFrames;
      if (area != null) {
        final first = widget.comp.nearestFrameAtTime(time: area.inPoint);
        final last = widget.comp.nearestFrameAtTime(time: area.outPoint);
        if (first < _compFrames && last > first && last > 0) {
          _workStart = first.clamp(0, _compFrames - 1);
          _workEnd = last.clamp(_workStart + 1, _compFrames);
          _hasWorkArea = true;
        }
      }
  }

  BridgeCompClock? get _clockQueued => exportQueueList()
      .where((item) => item.id == widget.queued)
      .firstOrNull
      ?.facts
      .clock;

  void _followQueued() {
    final clock = _clockQueued;
    if (clock != null &&
        (clock.trimmed, clock.frames) != (_trimmed, _compFrames)) {
      _refreshSource();
    }
  }

  void _scheduleRefresh() {
    _refreshTimer?.cancel();
    _refreshTimer = Timer(const Duration(milliseconds: 100), _refreshSource);
  }

  void _refreshSource() {
    final ui = widget.host;
    if (ui == null || ui.selectedComp != widget.comp) return;
    final (held, since, frames) = (_range, _trimmed, _compFrames);
    final shape = (_compWidth, _compHeight, _compFps);
    _readTiming();
    if (shape != (_compWidth, _compHeight, _compFps)) {
      _readPresets();
      _refit();
    }
    if (widget.queued != null) {
      if (_range != held && since == _trimmed) {
        final (start, end) = _compFrames < frames && held.$2 <= frames
            ? cutTo(held, _compFrames) ?? (_compFrames - 1, _compFrames)
            : held;
        _takeRange(start, end);
      }
    } else {
      _at = _at.clamp(0, max(0, _limit - 1));
      if (_span == _Span.workArea && !_hasWorkArea ||
          _span == _Span.edit && _editFrames <= 0 ||
          _span == _Span.regions && _regions.isEmpty) {
        _span = _Span.wholeComp;
      }
      _readRegion(ui, select: false);
      if (since != _trimmed) _showRange();
    }
    _readModels();
    _looked = null;
    _change(() {});
  }

  void _readRegion(LumitUiState ui, {required bool select}) {
    final range = ui.activeCutTimeSelection;
    _region = range != null && range.start < _limit && range.end > range.start
        ? (range.start, range.end.clamp(range.start + 1, _limit))
        : null;
    if (select && _region != null) _span = _Span.region;
    if (_span == _Span.region && _region == null) {
      _span = _defaultSpan;
    }
  }

  void _followRegion() {
    final ui = widget.host;
    if (ui == null ||
        ui.selectedComp != widget.comp ||
        widget.queued != null) {
      return;
    }
    if (_writingRange) return;
    if (widget.comp.frameClock().trimmed != _trimmed) return _refreshSource();
    _change(() => _readRegion(ui, select: true));
  }

  bool _writingRange = false;

  void _showRange() {
    final ui = widget.host;
    if (ui == null || widget.queued != null) return;
    final (start, end) = _spanRange;
    final show = _span == _Span.region || _span == _Span.custom;
    _writingRange = true;
    try {
      ui.cutTimeSelection.value = show
          ? (comp: widget.comp.internalid, start: start, end: end)
          : null;
      _region = show ? (start, end) : null;
    } finally {
      _writingRange = false;
    }
  }

  void _setRange(int start, int end) => _edit(() => _takeRange(start, end));

  void _setLiveRange(int start, int end) =>
      _setRange(start + _since, end + _since);

  void _takeRange(int start, int end) {
    _span = start == 0 && end == _compFrames ? _Span.wholeComp : _Span.custom;
    _rangeStart = start;
    _rangeEnd = end;
    _showRange();
  }

  @override
  void mark(int start, int end) => _mark(start, end);

  void _mark(int start, int end) {
    final ui = widget.host;
    final range = cutTo((start + _since, end + _since), _limit);
    if (ui == null || range == null) return;
    final (from, to) = range;
    if (widget.queued != null) {
      _setRange(from, to);
    } else {
      ui.cutTimeSelection.value =
          (comp: widget.comp.internalid, start: from, end: to);
    }
    ui.scrubTo(start.clamp(0, _limit - 1));
  }

  @override
  (int, int)? get clips {
    final ui = widget.host;
    final ids = ui?.timelineClipIds.value ?? const {};
    if (ui == null || ids.isEmpty) return null;
    var (start, end) = (_limit, 0);
    for (final id in ids) {
      final placed = ui.model.placement(id);
      if (placed == null) continue;
      final clip = placed.clip;
      final shown = clockOf(placed.entry.layer)?.spansOrEdge(
          clip.startFrame.toDouble(), clip.endFrame.toDouble());
      start = min(start, shown?.first.from.floorNear ?? clip.startFrame);
      end = max(end, shown?.last.to.ceil() ?? clip.endFrame);
    }
    return end > start ? (start, end) : null;
  }

  Widget _rangeChoices(LumitTheme t, LumitUiState ui) {
    return ValueListenableBuilder(
      valueListenable: ui.timelineClipIds,
      builder: (context, ids, _) => Wrap(
        spacing: 6,
        runSpacing: 4,
        children: [
          if (ids.isNotEmpty)
            HouseButton(
              onPressed: () {
                if (clips case final (int, int) of) _mark(of.$1, of.$2);
              },
              child: Text(l10n.cutMarkSelectedClips),
            ),
          if (_regions.isNotEmpty)
            HouseButton(
            onPressed: () {
              final box = context.findRenderObject() as RenderBox;
              showMenuAt<void>(
                context: context,
                position: box.localToGlobal(Offset(0, box.size.height)),
                rows: (close) => [
                  for (final (label, start, end) in _regions)
                    MenuRow(
                      onPressed: () {
                        close(null);
                        _mark(start, end);
                      },
                      child: Text('$label  $start - ${end - 1}'),
                    ),
                ],
              );
            },
            child: Text(l10n.cutSelectRegion),
          ),
        ],
      ),
    );
  }

  /// Whether the queued item it opened on had failed. Its settings cannot be
  /// changed in place, so it is queued again with the new ones.
  bool _failedItem = false;
  bool _ofRun = false;



  /// Open on a queued item's settings. Its footage was settled when it was
  /// queued, so that group goes.
  void _reopen(BridgeExportSpec spec, String path) {
    _queuedRegion = spec.useRegionOfInterest ? spec.region : null;
    _lacking = const [];
    _takeSpec(spec, exact: true);
    _change(() {
      _refill(spec, path);
      final (start, end) = (spec.rangeStartFrame, spec.rangeEndFrame);
      if (start < 0 || end <= start) {
        _span = _hasWorkArea ? _Span.workArea : _Span.wholeComp;
        _unsaidRange = _range;
      } else if (_hasWorkArea && start == _workStart && end == _workEnd) {
        _span = _Span.workArea;
      } else if (start == 0 && end == _editFrames && (_automatic || end != _compFrames)) {
        _span = _Span.edit;
      } else if (start == 0 && end == _compFrames) {
        _span = _Span.wholeComp;
      } else {
        _span = _Span.custom;
        _rangeStart = start;
        _rangeEnd = end;
      }
      _over = _target;
    });
  }

  void _refill(BridgeExportSpec spec, String? path) {
    _ownRate = spec.fps > 0;
    _fps = spec.fps > 0 ? spec.fps : _compFps;
    _resize = spec.width > 0 && spec.height > 0;
    _useRegion = spec.useRegionOfInterest;

    for (final field in spec.metadata) {
      var target = _metadata.where((m) => m.key == field.key).firstOrNull;
      if (target == null) {
        target = _MetaField.own(field.key);
        _metadata.add(target);
      }
      target.value.text = field.value;
    }
    _openFolder = spec.openFolder;
    _makeANoise = spec.makeANoise;
    _path = path ?? _path;
  }

  void _takeBack(ExportDraft held) {
    final spec = held.spec;
    if (widget.queued == null) _takeSpec(spec, exact: true, base: held.base);
    _change(() {
      _dirty = true;
      _refill(spec, held.path);
      _over = held.over;
      if (held.divisor != 1) {
        _divisor = held.divisor;
        _resize = false;
      }
      if (widget.queued != null) return;
      if (widget.on == null &&
          (held.on == '*'
              ? _computers.length > 1
              : _computers.any((c) => c.id == held.on))) {
        _on = held.on;
        _stays = held.stays;
        _watchComputers();
      }
      if (_span == _Span.region) return;
      final span = held.span;
      if (span == _Span.custom || span == _Span.region) {
        _span = _Span.custom;
        _rangeStart = held.range.$1;
        _rangeEnd = held.range.$2;
        final file = widget.file;
        if (file != null) _inside = widget.list?.groupOf(file).inside;
      } else if (span == _Span.wholeComp ||
          span == _Span.regions && _regions.isNotEmpty ||
          span == _Span.workArea && _hasWorkArea ||
          span == _Span.edit && _editFrames > 0) {
        _span = span;
      }
    });
  }

  bool _dirty = false;

  @override
  int? get row => widget.queued;

  @override
  (int, int) get range => _live(_range);

  @override
  void take(int start, int end) {
    _unsaidRange = null;
    _change(() => _takeRange(start + _since, end + _since));
  }

  @override
  bool keep() => !_dirty || row == null || _failedItem || _store();

  @override
  bool drop() {
    final lost = _dirty;
    _dirty = false;
    return lost;
  }

  Float64List? _queuedRegion;
  (int, int)? _unsaidRange;

  @override
  void dispose() {
    HardwareKeyboard.instance.removeHandler(_exportKeys);
    _workspace?.removeListener(_codecsAdded);
    if (_waiting != null) widget.list?.busy = false;
    _refreshTimer?.cancel();
    _lookTimer?.cancel();
    _forecastTimer?.cancel();
    cancelExportForecast();
    cancelExportSeeThrough();
    final host = widget.host;
    if (host?.exportSession case final session?) {
      if (identical(session.page, this)) session.page = null;
      if (_dirty && widget.list == null) {
        session.drafts[widget.queued ?? widget.comp] = _draft;
      }
    }
    if (host != null && _preview != null) {
      final source = host.exportSource;
      WidgetsBinding.instance.addPostFrameCallback((_) {
        if (identical(_preview, source.value)) source.value = null;
      });
    }
    widget.host?.cutTimeSelection.removeListener(_followRegion);
    widget.host?.model.removeListener(_scheduleRefresh);
    host?.exportSession.rows.removeListener(_followQueued);
    _waitTimer?.cancel();
    _computersTimer?.cancel();
    _scroll.dispose();
    _presetName.dispose();
    for (final field in _metadata) {
      field.dispose();
    }
    for (final also in _also) {
      also.suffix.dispose();
    }
    super.dispose();
  }

  ExportDraft get _draft => (
        spec: _spec,
        base: _base,
        path: _path,
        over: _over,
        span: _span,
        range: _span == _Span.custom ? (_rangeStart, _rangeEnd) : _spanRange,
        divisor: _resize ? 1 : _divisor,
        on: _on,
        stays: _stays,
      );

  bool get _still => _format.type == ExportOutputType.still;
  bool get _lone => exportIsLone(_format.key);
  bool get _videoFile => _videoContainers.contains(_format.extension);

  bool get _images => _format.type == ExportOutputType.imageSequence;

  /// Whether the chosen format writes a picture at all. A sound file does not,
  /// so the whole Picture section is drawn **disabled** (docs/15 §12A.3d's
  /// rule, widened from the row to the section).
  bool get _picture => _caps.video || _images || _still;
  bool get _sounds => _caps.audio && (_audio || !_picture);

  /// The span in comp frames, end exclusive.
  (int, int) get _range => _still ? (_at, _at + 1) : _spanRange;

  (int, int) get _spanRange => switch (_span) {
        _Span.workArea => (_workStart, _workEnd),
        _Span.wholeComp || _Span.regions => (0, _compFrames),
        _Span.edit => (0, _editFrames),
        _Span.region => _region!,
        _Span.custom => cutTo((_rangeStart, _rangeEnd),
                _inside == (_rangeStart, _rangeEnd) ? _compFrames : _limit) ??
            (0, _compFrames),
      };

  /// The size the file will be, in pixels: the comp's own (less whatever the
  /// crop takes off) divided by the resolution chosen, unless Resize says
  /// otherwise.
  (int, int) get _outputSize {
    if (_resize) return (_written(_resizeWidth), _written(_resizeHeight));
    final crop = _crop;
    final width = crop?.width ?? _compWidth;
    final height = crop?.height ?? _compHeight;
    return (
      _written((width / _divisor).round().clamp(1, 16384)),
      _written((height / _divisor).round().clamp(1, 16384)),
    );
  }

  int _written(int side) =>
      _caps.video && !_caps.anySize ? max(2, side & ~1) : side;

  /// The rate the file is written at: the one chosen, held to the fastest the
  /// format plays.
  double get _rate {
    final rate = _fps <= 0 ? _compFps : _fps;
    final most = _caps.maxFps;
    return most > 0 && rate > most ? most.toDouble() : rate;
  }

  bool get _limits => _hasMaxSize && _caps.bitRate && _caps.video;

  int get _writtenFrames {
    final list = widget.list;
    final spans = list == null || widget.file == null
        ? [('', _range.$1, _range.$2)]
        : list.groupOf(widget.file!).spansOf(widget.file!);
    final most = spans.fold(0, (most, s) => max(most, s.$3 - s.$2));
    return _compFps <= 0 ? most : (most * _rate / _compFps).round();
  }

  double? get _fileBytes {
    if (_forecast?.bytes case final bytes?) return bytes.toDouble();
    if (_caps.video && _bitrateBps <= 0 || _compFps <= 0) return null;
    final (start, end) = _range;
    final sound = _caps.audioBitRate || _caps.audioDepths.length < 2
        ? _audioRate
        : _audioSampleRate * _audioDepth * _audioChannels;
    final bits = (_caps.video ? _bitrateBps : 0) + (_sounds ? sound : 0);
    return _held(_caps, bits * (end - start).clamp(0, 1 << 30) / _compFps / 8);
  }

  double _held(BridgeFormatCaps caps, double bytes) =>
      _hasMaxSize && caps.bitRate && caps.video
          ? min(bytes, _maxSize * 1e6)
          : bytes;

  double? _bytesAs(String codec) {
    if (_compFps <= 0) return null;
    final caps = exportCapsOf(codec);
    final (start, end) = _range;
    final seconds = (end - start).clamp(0, 1 << 30) / _compFps;
    final (width, height) = _outputSize;
    final rate = caps.maxFps > 0 ? min(_rate, caps.maxFps.toDouble()) : _rate;
    final sound = !caps.audio || caps.video && !_audio
        ? 0
        : caps.audioBitRate
            ? _audioRate / 8
            : _audioSampleRate * _audioChannels * max(_audioDepth, 16) / 8;
    if (exportContainerOf(codec) == _soundOnly) return sound * seconds;
    final perPixel = exportPixelBytes(codec, _depth);
    final picture = perPixel != null
        ? perPixel * width * height * rate
        : exportResolvedBitrate(
                    spec: _settings(codec: codec),
                    width: width,
                    height: height,
                    fps: rate,
                    frames: (seconds * rate).round())
                .toInt() /
            8;
    return picture <= 0 ? null : _held(caps, (picture + sound) * seconds);
  }

  String get _summary {
    final (start, end) = _range;
    final span = (end - start).clamp(0, 1 << 30);
    final seconds = _compFps <= 0 ? 0.0 : span / _compFps;
    // The span's own frames at the rate the file is written, counted as the
    // engine counts them.
    final frames =
        _rate == _compFps ? span : (seconds * _rate).round().clamp(1, 1 << 30);
    return l10n.exportSummary('$frames', seconds.toStringAsFixed(1));
  }

  Widget _ending(LumitTheme t) {
    final trouble = _waiting ?? _remoteSummary;
    final bytes = (_caps.video ? _forecast?.bytes : _fileBytes?.round()) ?? 0;
    final size = fileSize(bytes);
    final takes = _forecast?.seconds;
    final room = _remoteStays ? null : _faults?.room;
    final lines = [
      if (bytes > 0)
        _forecast?.under ?? false
            ? l10n.exportUnder(size)
            : l10n.exportAbout(size),
      if (takes != null) _takes(takes),
    ];
    final more = [
      ...lines.skip(1),
      if (room != null) l10n.exportFree(fileSize(room.toInt())),
    ].join(' \u00b7 ');
    final (:sizes, :rest) = _widest;
    return ExportEnding(
      first: lines.firstOrNull ?? '',
      second: more,
      said: trouble == null
          ? (_refusal.isEmpty ? _lacksLine(t) : null) ??
              (lines.isNotEmpty
                  ? null
                  : Text(_summary,
                      key: const ValueKey('export-summary'),
                      style: t.body.copyWith(color: t.textSecondary)))
          : Text(trouble,
              key: const ValueKey('export-summary'),
              style: t.body),
      firsts: [_summary, ...sizes],
      seconds: rest,
      actions: _actions,
    );
  }

  ({List<String> sizes, List<String> rest}) get _widest {
    final most = 999.9.toStringAsFixed(1);
    return (
      sizes: [
        l10n.exportAbout('$most ${l10n.unitMb}'),
        l10n.exportUnder('$most ${l10n.unitMb}'),
      ],
      rest: [
        [
          l10n.exportTakesMinutes('59'),
          l10n.exportFree('$most ${l10n.unitGb}'),
        ].join(' \u00b7 '),
      ],
    );
  }

  List<HouseButton> get _actions => [
        if (_waiting != null)
          HouseButton(
            key: const ValueKey('export-footage-cancel'),
            onPressed: _stopWaiting,
            padding: const EdgeInsets.symmetric(horizontal: 12),
            child: Text(l10n.cancel),
          ),
        if (widget.queued != null) ...[
          HouseButton(
            key: const ValueKey('export-cancel-queued'),
            onPressed: () {
              drop();
              widget.onClose();
            },
            padding: const EdgeInsets.symmetric(horizontal: 12),
            child: Text(l10n.cancel),
          ),
          HouseButton(
            key: const ValueKey('export-save-queued'),
            primary: true,
            autofocus: widget.host == null,
            padding: const EdgeInsets.symmetric(horizontal: 16),
            onPressed: _canQueue ? _saveQueued : null,
            child: Text(_failedItem ? l10n.exportQueueAgain : l10n.save),
          ),
        ] else ...[
          // Another computer's queue is its own, so there is nothing to
          // add to here.
          if (_on.isEmpty)
            HouseButton(
              key: const ValueKey('export-add-to-queue'),
              onPressed: _canQueue ? () => _queue(start: false) : null,
              padding: const EdgeInsets.symmetric(horizontal: 12),
              child: Text(l10n.exportAddToQueue),
            ),
          if (_on.isNotEmpty ||
              widget.host?.exportSession.delivery.active == null)
            HouseButton(
              key: const ValueKey('export-start'),
              primary: true,
              autofocus: widget.host == null,
              padding: const EdgeInsets.symmetric(horizontal: 16),
              onPressed: !_canQueue
                  ? null
                  : _on.isEmpty
                      ? () => _queue(start: true)
                      : _send,
              child: Text(l10n.exportAction),
            ),
        ],
      ];

  String _takes(double seconds) => seconds < 55
      ? l10n.exportTakesSeconds('${max(1, seconds.round())}')
      : seconds < 3600
          ? l10n.exportTakesMinutes('${max(1, (seconds / 60).round())}')
          : l10n.exportTakesHours((seconds / 3600).toStringAsFixed(1));

  BridgeExportLoudness? get _loudness {
    final pick = _loudnessPick;
    final lufs = pick is double
        ? pick
        : pick == _targetPick
            ? _compTarget?.lufs
            : pick == _customPick
                ? _customLufs
                : null;
    return lufs == null
        ? null
        : BridgeExportLoudness(lufs: lufs, truePeakDb: _truePeakDb);
  }

  BridgeExportSpec get _spec => _settings();

  BridgeExportSpec _settings(
      {(int, int)? sample, bool asPreset = false, String? codec}) {
    final (start, end) = sample ?? (_range == _unsaidRange ? (-1, -1) : _range);
    final (width, height) = _outputSize;
    final own = !_resize && _divisor == 1;
    return BridgeExportSpec(
      preset: _preset,
      codec: codec ?? _format.key,
      // Zero means "the composition's own size", which is what the engine
      // would work out anyway — sending it back only when it differs keeps a
      // preset's own size from being overwritten by this dialog's arithmetic.
      width: own ? 0 : width,
      height: own ? 0 : height,
      bitrateMbps: _bitrate,
      peakMbps: _peak,
      maxBytes: _hasMaxSize ? (_maxSize * 1e6).round() : 0,
      bitrateAuto: _autoBitrate,
      constantBitrate: _constantBitrate,
      fps: _ownRate ? _fps : 0,
      rangeStartFrame: start,
      rangeEndFrame: end,
      includeAudio: _audio,
      audioBitRate: _audioRate,
      audioRate: _audioSampleRate,
      audioDepth: _audioDepth,
      audioChannels: _audioChannels,
      depth: _depth,
      alphaChannel: _alphaChannel,
      straightAlpha: _straightAlpha,
      colourSpace: _colourSpace,
      resample: _resample,
      fill: _resize && _fill,
      renderGuides: _renderGuides,
      captions: asPreset ? _captions : _captionsOut,
      motionBlur: _motionBlur,
      retimeBlend: _retimeBlend,
      useProxies: _useProxies,
      cropTop: _cropTop,
      cropLeft: _cropLeft,
      cropBottom: _cropBottom,
      cropRight: _cropRight,
      useRegionOfInterest: _useRegion,
      region: _queuedRegion ?? Float64List.fromList(widget.region ?? const []),
      metadata: [
        for (final field in _metadata)
          // Both halves, or neither: a value under no name has nowhere to go,
          // and a name over no value writes an empty field.
          if (field.key.isNotEmpty && field.value.text.trim().isNotEmpty)
            BridgeMetadataField(key: field.key, value: field.value.text.trim()),
      ],
      qualityDivisor: _quality,
      effects: _effects,
      honourSolo: _honourSolo,
      makeANoise: sample == null && _makeANoise,
      openFolder: sample == null && _openFolder,
      gifDither: _gifDither,
      gifPalettePerFrame: _gifPalettePerFrame,
      gifPlays: _gifPlays,
      loudness: _loudness,
      stems: sample == null && _stems && (asPreset||_on.isEmpty),
      also: sample == null ? _alsoProbe ?? _alsoSpec : const [],
    );
  }

  /// Every field change comes through here: the state is written, and then the
  /// four answers only the engine can give are read again — the capability row
  /// for the chosen format, whatever it refuses, the crop it resolves and the
  /// bitrate it will run at. Doing it here rather than in `build` is what keeps
  /// the rebuild path free of bridge calls.
  ExportSource? _preview;

  void _edit(VoidCallback change) {
    _touch();
    _change(change);
  }

  void _touch() {
    widget.host?.exportSession.pickSettings();
    if (widget.file case final file?) widget.list?.touched(file);
    _dirty = true;
  }

  void _change(VoidCallback change) => setState(() {
        change();
        _recompute();
      });

  void _recompute() {
    _caps = exportFormatCaps(codec: _format.key);
    final spec = _spec;
    _crop = exportCropFor(
      spec: spec,
      compWidth: _compWidth,
      compHeight: _compHeight,
    );
    final (width, height) = _outputSize;
    _bitrateBps = exportResolvedBitrate(
            spec: spec,
            width: width,
            height: height,
            fps: _rate,
            frames: _writtenFrames)
        .toInt();
    // Asked of the composition, not free-standing: whether a colour space can
    // be delivered is a question about this project's colour config.
    _check = widget.comp.exportSpecCheck(spec: spec);
    _asPreset = widget.comp.exportIsPreset(opening: _opening);
    if (widget.list case final list?) {
      if (_ready) {
        list.take(widget.file!, _draft);
        widget.file!.unfilled = [
          for (final field in _metadata)
            if (field.name != null && field.value.text.trim().isEmpty)
              field.key,
        ];
      }
      _path = list.wanted(widget.file!);
    } else {
      _recomputeAlso();
      unawaited(_lookForFaults());
      _reckon();
    }
    _lookTimer?.cancel();
    _lookTimer = Timer(const Duration(milliseconds: 250), _lookThrough);
    final ui = widget.host;
    if (ui == null || kIsWeb) return;
    final source = _preview = ExportSource(widget.comp, (at, playback) {
      if (!mounted ||
          _on.isNotEmpty ||
          _format.type != ExportOutputType.video ||
          _check.isNotEmpty) {
        return null;
      }
      final (first, last) = range;
      if (at < first || at >= last) return null;
      final (width, height) = _outputSize;
      final capacity = (96 * 1024 * 1024 ~/ (width * height * 4).clamp(1, 1 << 32)).clamp(1, 16);
      final frames = (capacity * _compFps / _rate).floor().clamp(1, capacity);
      final (from, to) = playback
          ? (at, (at + frames).clamp(at + 1, last))
          : (_rate == _compFps ? (at - 2).clamp(first, at) : at, at + 1);
      return exportSpecSample(
          spec: _settings(sample: (from, to)),
          first: from,
          end: to,
          width: width,
          height: height,
          fps: _rate,
          frames: _writtenFrames);
    }, range: _live(_spanRange), mark: _setLiveRange);
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (mounted && identical(_preview, source)) {
        ui.exportSource.value = source;
      }
    });
  }

  void _reckon([Duration after = const Duration(milliseconds: 700)]) {
    _forecastTimer?.cancel();
    cancelExportForecast();
    _forecast = null;
    if (kIsWeb ||
        widget.queued != null ||
        _on.isNotEmpty ||
        !_picture ||
        _check.isNotEmpty) {
      return;
    }
    final spec = _spec;
    try {
      _forecast = widget.comp.exportForecastKnown(spec: spec);
    } catch (_) {
      return;
    }
    if (_forecast case final known? when !known.rough) return;
    late final Timer asked;
    asked = _forecastTimer = Timer(after, () async {
      final BridgeExportForecast? found;
      try {
        found = await widget.comp.exportForecast(spec: spec);
      } catch (_) {
        return;
      }
      if (!mounted || !identical(asked, _forecastTimer)) return;
      if (found == null) {
        _looked = null;
        _reckon(const Duration(seconds: 2));
      } else {
        final looked = _lookThrough();
        setState(() => _forecast = found);
        await looked;
        if (found.rough && mounted && identical(asked, _forecastTimer)) {
          _reckon(Duration.zero);
        }
      }
    });
  }

  Future<void> _lookForFaults() async {
    final asked = _faultsAsked = Object();
    final path = _path;
    try {
      final found = await widget.comp.exportFaults(
          spec: _spec, path: path ?? '', except: widget.queued);
      if (!mounted || !identical(asked, _faultsAsked)) return;
      setState(() {
        _faults = found;
        _faultsPath = path;
      });
    } catch (_) {
    }
  }

  Future<void> _lookThrough() async {
    if (widget.host == null || kIsWeb || !_picture) return;
    final (first, last) = _range;
    final look = (first, last, _honourSolo, _effects, _renderGuides);
    if (look == _looked) return;
    _looked = look;
    try {
      final seen = await widget.comp
          .exportSeeThrough(spec: _spec, frame: (first + last) ~/ 2);
      if (!mounted || look != _looked) return;
      if (seen != _seeThrough) setState(() => _seeThrough = seen);
      final list = widget.list;
      final of = list?.groupOf(widget.file!);
      if (list == null || of == null || of.seeThrough == seen) return;
      of.seeThrough = seen;
      list.changed();
    } catch (_) {
    }
  }

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    return DialogFrame(
      width: exportDialogWidth,
      docked: widget.host != null,
      children: [
        if (widget.host == null) dialogTitleBar(
          t,
          title: l10n.exportAction,
          subject: _compName,
          onClose: widget.onClose,
          keyPrefix: 'export',
        ),
        // Vertical metrics never squish (§12A.6): when the window is too short
        // for every group, the body scrolls rather than the rows shrinking.
        ConstrainedBox(
          constraints: BoxConstraints(
            maxHeight: (MediaQuery.sizeOf(context).height - exportChromeHeight)
                .clamp(exportRowHeight, 4000),
          ),
          child: SingleChildScrollView(
            controller: _scroll,
            child: Column(
              mainAxisSize: MainAxisSize.min,
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                if (widget.above case final above?) above,
                if (_lacking.isNotEmpty)
                  Padding(
                    padding: exportBodyPadding,
                    child: _footageGroup(t),
                  ),
                _essentials(t),
                if (widget.host case final ui? when widget.list == null)
                  Padding(
                      padding: exportBodyPadding, child: _rangeChoices(t, ui)),
                if (!_lone || _still) _compositionGroup(t),
                if (!_lone) _timeGroup(t),
                if (!_lone || _still) ...[_pictureGroup(t), _colourGroup(t)],
                if (!_lone || exportIsStems(_format.key)) _audioGroup(t),
                if (!_lone) _metadataGroup(t),
              ],
            ),
          ),
        ),
        Column(mainAxisSize: MainAxisSize.min, children: [
          _checkLines(t),
          if (widget.list != null) _listFooter(t) else ListenableBuilder(
            listenable: widget.host?.exportSession.delivery ??
                const AlwaysStoppedAnimation(0),
            builder: (context, _) => _ending(t),
          ),
        ]),
      ],
    );
  }

  String get _refusal => _waiting != null ? '' : _refused ?? _check;

  late final Workspace? _workspace = widget.host?.workspace ??
      Provider.of<LumitUiState?>(context, listen: false)?.workspace;
  late List<String> _added = _workspace?.addedCodecs ?? const [];

  void _codecsAdded() {
    final now = _workspace!.addedCodecs;
    if (!identical(now, _added)) _change(() => _added = now);
  }

  bool _offers(_Format f) =>
      f.key == _format.key ||
      switch (exportExtraOf(f.key)) {
        null => true,
        final codec => _added.contains(codec),
      };

  void _addCodecs(List<String> terms) {
    final named = terms.isEmpty
        ? null
        : exportExtras
            .where((c) => menuFinds('${c.name} ${c.words}', terms))
            .firstOrNull;
    showSettingsWindowFrb(context,
        initialPage: SettingsPage.export,
        row: named?.name ?? l10n.settingsCodecs);
  }

  Future<void> _openAddons() async {
    await showSettingsWindowFrb(context,
        initialPage: SettingsPage.addons, row: _addon);
    if (mounted) setState(_readModels);
  }

  void _readModels() {
    try {
      _unread = widget.comp.unreadModels();
      if (_addon != null) {
        _addon = widget.comp.addonNeeded(spec: _spec);
        if (_addon == null) _refused = null;
      }
    } catch (_) {
    }
  }

  /// A spec the format will actually carry. A refusal heads the lines above the
  /// footer, so the reason is read before the button is missed.
  /// Somewhere to write is not asked for here: with none chosen yet, pressing
  /// the button asks.
  bool get _canQueue => _check.isEmpty && _waiting == null;

  String _foldReading(ExportSection section) {
    final (width, height) = _outputSize;
    return switch (section) {
      ExportSection.composition => [
          _qualityLabel(_quality),
          l10n.exportReadingSize('$width', '$height'),
        ],
      ExportSection.time => [
          if (widget.list == null) _spanLabel(_span),
          _summary,
          if (_rate != _compFps) '${exportRate(_rate)} ${l10n.unitFps}',
        ],
      ExportSection.picture => [
          _alphaChannel ? l10n.exportChannelsRgbAlpha : l10n.exportChannelsRgb,
          _depthLabel(_depth),
          if (_dnxhrKind case final kind?) kind,
          if (_caps.video && _bitrateBps > 0)
            l10n.exportReadingVideoRate(_megabits(_bitrateBps / 1e6)),
        ],
      ExportSection.colour => [_colourSpaceLabel(_colourSpace)],
      ExportSection.audio => _sounds
          ? [
              if (exportSoundOf(_format.key) case final sound?)
                _soundName(sound),
              _sampleRateLabel(_audioSampleRate),
              _audioChannels == 1 ? l10n.exportAudioMono : l10n.exportAudioStereo,
              if (_caps.audioBitRate)
                l10n.exportReadingAudioRate('${_audioRate ~/ 1000}'),
              if (_loudness case final loudness?)
                loudnessTargetLabel(loudness.lufs),
            ]
          : [l10n.off],
      ExportSection.metadata => [
          for (final field in _metadata)
            if (field.value.text.isNotEmpty) field.value.text,
        ],
    }.join(' · ');
  }

  Widget _essentials(LumitTheme t) => Padding(
        key: const ValueKey('export-preset-strip'),
        padding: const EdgeInsets.symmetric(
            horizontal: dialogPadding, vertical: 8),
        child: Column(
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            if (!_lone) _row(
              t,
              l10n.exportPreset,
              Row(children: [
                Expanded(
                  child: GestureDetector(
                    onSecondaryTapDown: (d) => showMenuAt<void>(
                      context: context,
                      position: d.globalPosition,
                      rows: (close) =>
                          _presetRows(() => close(null), saveAs: true),
                    ),
                    child: SizedBox(
                      height: dialogControlHeight,
                      child: BareDropdown<String>(
                        key: const ValueKey('export-preset'),
                        value: _asPreset ? _preset : '',
                        options: ['', ..._presets.map((p) => p.name)],
                        label: (p) => p.isEmpty ? l10n.custom : p,
                        group: _presets.heading,
                        aside: (p) =>
                            _presetReason(p) ?? _presets.beside(p),
                        words: _presets.words,
                        disabledReason: _presetReason,
                        onChanged: (name) {
                          _touch();
                          _applyPreset(name);
                        },
                      ),
                    ),
                  ),
                ),
                const SizedBox(width: 6),
                _stripButton(t, 'export-preset-save-as',
                    l10n.exportPresetSaveAs, () => _nameAPreset('')),
                const SizedBox(width: 6),
                _presetMore(t),
              ]),
            ),
            // Naming a preset: the one line *Edit* and *Save as…* both open,
            // because saving over a name and renaming into it are the same act
            // (the store replaces a preset of that name in its own row).
            if (_naming)
              _row(
                t,
                l10n.exportPresetName,
                Row(children: [
                  Expanded(
                    child: HouseTextField(
                      key: const ValueKey('export-preset-name'),
                      controller: _presetName,
                      width: double.infinity,
                      autofocus: true,
                      fill: t.surface0,
                      onSubmitted: (_) => _savePreset(),
                    ),
                  ),
                  const SizedBox(width: 6),
                  _stripButton(t, 'export-preset-save', l10n.save, _savePreset),
                  if (_presets.owns(_preset)) ...[
                    const SizedBox(width: 6),
                    _stripButton(
                        t, 'export-preset-delete', l10n.delete, _deletePreset),
                  ],
                  const SizedBox(width: 6),
                  _stripButton(t, 'export-preset-cancel', l10n.cancel,
                      () => setState(() => _naming = false)),
                ]),
              ),
            _row(
              t,
              l10n.exportFormat,
              _lone
                  ? dialogDropdown<_Format>(
                      t,
                      id: 'export-format',
                      value: _format,
                      options: [
                        for (final f in _loneFormats)
                          if (f.type == _format.type && _offers(f)) f,
                      ],
                      label: (f) => f.label,
                      onChanged: _setFormat,
                    )
                  : ExportFormatBoxes(
                      keys: [_format.key],
                      clear: _seeThrough || _alphaChannel,
                      bytes: _bytesAs,
                      added: _added,
                      onAdd: kIsWeb ? null : _addCodecs,
                      onChanged: (keys) => _setFormat(_formatOf(keys.single)!),
                    ),
            ),
            if (_still) _frameRow(t),
            if (widget.list == null) ...[
            if (_computers.isNotEmpty) ..._remoteRows(t),
            _row(
              t,
              l10n.exportWriteTo,
              Row(children: [
                Expanded(
                  child: GestureDetector(
                    onSecondaryTapDown: _remoteStays
                        ? null
                        : (d) => _pathMenu(d.globalPosition),
                    child: _remoteStays
                        ? _well(t, _stayingName,
                            key: const ValueKey('export-path'),
                            tone: t.textMuted,
                            lead: _computerName(_on))
                        : _well(
                            t,
                            _path == null
                                ? l10n.exportNotChosen
                                : _leaf(_lands!),
                            key: const ValueKey('export-path'),
                            tone: t.textMuted,
                            tip: _lands,
                          ),
                  ),
                ),
                // A page has no folders: the browser asks where as it starts.
                if (!kIsWeb && !_remoteStays) ...[
                  const SizedBox(width: 6),
                  // A floor rather than a width: a longer word for Browse grows
                  // the button instead of wrapping.
                  ConstrainedBox(
                    constraints: const BoxConstraints(
                        minWidth: exportButtonWidth,
                        minHeight: dialogControlHeight,
                        maxHeight: dialogControlHeight),
                    child: HouseButton(
                      key: const ValueKey('export-choose'),
                      onPressed: _choose,
                      child: Text(l10n.exportBrowseEllipsis, style: t.body),
                    ),
                  ),
                ],
              ]),
            ),
            ..._alsoRows(t),
            ],
            // *When done* is two independent answers: a long export left
            // running wants the sound and the folder both.
            if (!_lone) _row(
              t,
              l10n.exportWhenDone,
              Wrap(spacing: 16, runSpacing: 6, children: [
                _tick(t, 'export-make-a-noise', l10n.exportMakeANoise,
                    _makeANoise, (on) => _edit(() => _makeANoise = on)),
                _tick(t, 'export-open-folder', l10n.exportOpenFolder,
                    _openFolder, (on) => _edit(() => _openFolder = on)),
              ]),
            ),
          ],
        ),
      );

  Widget _frameRow(LumitTheme t) => _row(
        t,
        l10n.compGroupFrame,
        Row(children: [
          SizedBox(
            width: exportNumberWell,
            height: dialogControlHeight,
            child: DragValueField(
              key: const ValueKey('export-frame'),
              value: _at + _compStart,
              min: _compStart,
              max: _compStart + max(0, _limit - 1),
              fill: t.surface0,
              onChanged: (v) => _edit(() => _at = v.toInt() - _compStart),
            ),
          ),
          const SizedBox(width: 6),
          _stripButton(
              t,
              'export-frame-playhead',
              l10n.exportUsePlayhead,
              () => _edit(() => _at = (widget.host!.playheadFrame.value + _since)
                  .clamp(0, max(0, _limit - 1)))),
        ]),
      );

  Widget _presetMore(LumitTheme t) => LumitTooltip(
        message: l10n.exportPresetMore,
        child: Builder(
          builder: (context) => SizedBox(
            width: dialogControlHeight,
            height: dialogControlHeight,
            child: HouseButton(
              key: const ValueKey('export-preset-more'),
              padding: EdgeInsets.zero,
              onPressed: () {
                final box = context.findRenderObject()! as RenderBox;
                showMenuAt<void>(
                  context: context,
                  position: box.localToGlobal(Offset(0, box.size.height + 2)),
                  rows: (close) => _presetRows(() => close(null)),
                );
              },
              child: glyph.LumitIcon(LumitIcons.more,
                  size: 12, colour: t.textSecondary),
            ),
          ),
        ),
      );

  /// What can be done with the preset in force: the three dots' rows, and
  /// Save as… before them on the preset's own right-click, where the button
  /// beside it is not in reach. The default wears a tick, as a choice does.
  List<Widget> _presetRows(VoidCallback close, {bool saveAs = false}) {
    // Greyed for a shipped preset, which is not yours to change or delete.
    final own = _presets.owns(_preset);
    return [
      if (saveAs)
        MenuRow(
          key: const ValueKey('export-preset-save-as-row'),
          onPressed: () {
            close();
            _nameAPreset('');
          },
          child: MenuLabel(l10n.exportPresetSaveAs),
        ),
      MenuRow(
        key: const ValueKey('export-preset-edit'),
        enabled: own,
        onPressed: () {
          close();
          _nameAPreset(_preset);
        },
        child: MenuLabel(l10n.exportPresetEdit, enabled: own),
      ),
      MenuRow(
        key: const ValueKey('export-preset-set-default'),
        onPressed: () {
          close();
          _setAsDefault();
        },
        child: MenuLabel(l10n.exportPresetSetDefault,
            ticked: widget.comp.exportIsDefault(opening: _opening)),
      ),
      const MenuDivider(),
      MenuRow(
        key: const ValueKey('export-preset-delete-row'),
        enabled: own,
        onPressed: () {
          close();
          _deletePreset();
        },
        child: MenuLabel(l10n.delete, enabled: own),
      ),
    ];
  }

  void _pathMenu(Offset at) {
    final path = _path;
    final folder = path == null || kIsWeb ? null : File(path).parent.path;
    final folderThere = folder != null && Directory(folder).existsSync();
    showMenuAt<void>(
      context: context,
      position: at,
      rows: (close) => [
        MenuRow(
          key: const ValueKey('export-path-copy'),
          enabled: path != null,
          onPressed: () {
            close(null);
            Clipboard.setData(ClipboardData(text: path!));
          },
          child: Text(l10n.welcomeCopyPath),
        ),
        if (!kIsWeb) ...[
          MenuRow(
            key: const ValueKey('export-path-browse'),
            onPressed: () {
              close(null);
              _choose();
            },
            child: Text(l10n.exportBrowseEllipsis),
          ),
          MenuRow(
            key: const ValueKey('export-path-folder'),
            enabled: folderThere,
            onPressed: () {
              close(null);
              if (!revealInFolder(path: path!)) revealInFolder(path: folder!);
            },
            child: Text(l10n.projectShowInFolder),
          ),
        ],
      ],
    );
  }

  /// A strip button at its content width — §12A.4's 12 either side of an
  /// outlined label, which is the whole of the clipping fix.
  Widget _stripButton(
          LumitTheme t, String id, String label, VoidCallback onPressed,
          {bool active = false}) =>
      SizedBox(
        height: dialogControlHeight,
        child: HouseButton(
          key: ValueKey<String>(id),
          padding: const EdgeInsets.symmetric(horizontal: 12),
          active: active,
          onPressed: onPressed,
          child: Text(label, style: t.body),
        ),
      );

  /// How the composition is drawn on the way out. A format with no picture
  /// leaves the whole group dead, and `ExportSpec::render_options` hands a
  /// sound-only export the defaults, so a solo switch left ignored here cannot
  /// decide what a `.wav` contains.
  Widget _compositionGroup(LumitTheme t) {
    final dim = !_picture;
    return _group(
      t,
      ExportSection.composition,
      l10n.exportGroupComposition,
      [
        if (_unread.isNotEmpty)
          _warning(t, l10n.exportModelsUnread(_unread.join(', ')),
              key: const ValueKey('export-models-unread')),
        _columns(
          _row(
            t,
            l10n.exportQuality,
            dialogDropdown<int>(
              t,
              id: 'export-quality',
              value: _quality,
              options: const [1, 2, 3, 4],
              label: _qualityLabel,
              onChanged: (q) => _edit(() => _quality = q),
            ),
            dimmed: dim,
          ),
          _row(
            t,
            l10n.exportEffects,
            dialogDropdown<bool>(
              t,
              id: 'export-effects',
              value: _effects,
              options: const [true, false],
              label: (on) =>
                  on ? l10n.exportCurrentSettings : l10n.exportAllOff,
              onChanged: (on) => _edit(() => _effects = on),
            ),
            labelColumn: exportLabelColumnPaired,
            dimmed: dim,
          ),
        ),
        _columns(
          _row(
            t,
            l10n.exportResolution,
            dialogDropdown<int>(
              t,
              id: 'export-resolution',
              value: _divisor,
              options: const [1, 2, 3, 4],
              label: (d) => d == 1
                  ? l10n.exportResolutionFull('$_compWidth', '$_compHeight')
                  : l10n.exportResolutionFraction(
                      '$d',
                      '${(_compWidth / d).round()}',
                      '${(_compHeight / d).round()}',
                    ),
              onChanged: (d) => _edit(() => _divisor = d),
            ),
            dimmed: dim || _resize,
          ),
          _row(
            t,
            l10n.exportSoloSwitches,
            dialogDropdown<bool>(
              t,
              id: 'export-solo',
              value: _honourSolo,
              options: const [true, false],
              label: (on) =>
                  on ? l10n.exportCurrentSettings : l10n.exportAllOff,
              onChanged: (on) => _edit(() => _honourSolo = on),
            ),
            labelColumn: exportLabelColumnPaired,
            dimmed: dim,
          ),
        ),
        // Both default to the delivery answer rather than to the project's
        // own: an export reads the originals and leaves the guide layers out,
        // whatever is switched on to work with.
        _columns(
          _row(
            t,
            l10n.exportProxies,
            dialogDropdown<bool>(
              t,
              id: 'export-proxies',
              value: _useProxies,
              options: const [false, true],
              label: (on) =>
                  on ? l10n.exportProxiesAll : l10n.exportProxiesNone,
              onChanged: (on) => _edit(() => _useProxies = on),
            ),
            dimmed: dim,
          ),
          _row(
            t,
            l10n.exportGuideLayers,
            dialogDropdown<bool>(
              t,
              id: 'export-guide-layers',
              value: _renderGuides,
              options: const [false, true],
              label: (on) =>
                  on ? l10n.exportCurrentSettings : l10n.exportAllOff,
              onChanged: (on) => _edit(() => _renderGuides = on),
            ),
            labelColumn: exportLabelColumnPaired,
            dimmed: dim,
          ),
        ),
        _columns(
          _row(
            t,
            l10n.exportColourDepth,
            _depthDropdown(t, 'export-colour-depth'),
            dimmed: dim,
          ),
          null,
        ),
        if (_hasCaptions) _captionsRow(t, dim),
      ],
      dimmed: dim,
    );
  }

  @override
  _Span get span => _span;

  @override
  List<_Span> get spans => [
        if (_editFrames > 0 && (_automatic || _editFrames != _compFrames))
          _Span.edit,
        if (_region != null) _Span.region,
        if (_hasWorkArea) _Span.workArea,
        if (!_automatic || _editFrames == 0 || _span == _Span.wholeComp)
          _Span.wholeComp,
        _Span.custom,
        if (widget.list != null && _regions.isNotEmpty) _Span.regions,
      ];

  @override
  void turnTo(_Span span) => _edit(() {
        final (start, end) = _spanRange;
        _span = span;
        if (span == _Span.custom) {
          _rangeStart = start;
          _rangeEnd = end;
        }
        _showRange();
      });

  String _spanLabel(_Span span) =>
      exportSpanLabel(span, (_workStart, _workEnd), _compStart);

  Widget _timeGroup(LumitTheme t) {
    final (start, end) = _range;
    return _group(
      t,
      ExportSection.time,
      l10n.exportGroupTime,
      [
        _columns(
          widget.list != null ? null : _row(
            t,
            l10n.exportSpan,
            dialogDropdown<_Span>(
              t,
              id: 'export-span',
              value: _span,
              options: spans,
              label: _spanLabel,
              onChanged: turnTo,
            ),
          ),
          _row(
            t,
            l10n.frameRate,
            Row(children: [
              Expanded(
                child: SizedBox(
                  height: dialogControlHeight,
                  child: RateField(
                    key: const ValueKey('export-fps'),
                    rate: fractionOf(_rate),
                    min: 1,
                    max: _caps.maxFps > 0 ? _caps.maxFps.toDouble() : 240,
                    word: ValueChoice.word(
                      l10n.sourceTextRateComp,
                      value: _compFps,
                      chosen: !_ownRate,
                      onPicked: () => _edit(() {
                        _ownRate = false;
                        _fps = _compFps;
                      }),
                    ),
                    onChanged: (rate) => _edit(() {
                      _ownRate = true;
                      _fps = rate.$1 / rate.$2;
                    }),
                  ),
                ),
              ),
              const SizedBox(width: 6),
              Text(l10n.unitFps, style: dialogMono(t)),
            ]),
            labelColumn: exportLabelColumnPaired,
          ),
        ),
        _columns(
          _row(
            t,
            l10n.exportMotionBlur,
            dialogDropdown<int>(
              t,
              id: 'export-motion-blur',
              value: _motionBlur,
              options: const [0, 1, 2],
              label: (v) => switch (v) {
                0 => l10n.exportCurrentSettings,
                1 => l10n.exportOnForCheckedLayers,
                _ => l10n.exportOffForAllLayers,
              },
              onChanged: (v) => _edit(() => _motionBlur = v),
            ),
          ),
          _row(
            t,
            l10n.exportRetimeBlend,
            dialogDropdown<int>(
              t,
              id: 'export-retime-blend',
              value: _retimeBlend,
              options: const [0, 1],
              label: (v) => v == 0
                  ? l10n.exportCurrentSettings
                  : l10n.exportOffForAllLayers,
              onChanged: (v) => _edit(() => _retimeBlend = v),
            ),
            labelColumn: exportLabelColumnPaired,
          ),
        ),
        if (_span == _Span.custom)
          _row(
            t,
            l10n.exportSpanFrames,
            Row(children: [
              SizedBox(
                width: exportNumberWell,
                height: dialogControlHeight,
                child: DragValueField(
                  key: const ValueKey('export-range-start'),
                  value: _compStart + start,
                  min: _compStart,
                  max: _compStart + _limit - 1,
                  fill: t.surface0,
                  onChanged: (v) => _edit(() {
                    _rangeStart = v.toInt() - _compStart;
                    _rangeEnd = max(end, _rangeStart + 1);
                    _showRange();
                  }),
                ),
              ),
              Padding(
                padding: const EdgeInsets.symmetric(horizontal: 6),
                child: Text('–', style: dialogMono(t)),
              ),
              SizedBox(
                width: exportNumberWell,
                height: dialogControlHeight,
                child: DragValueField(
                  key: const ValueKey('export-range-end'),
                  value: _compStart + end - 1,
                  min: _compStart,
                  max: _compStart + _limit - 1,
                  fill: t.surface0,
                  onChanged: (v) => _edit(() {
                    _rangeEnd = v.toInt() + 1 - _compStart;
                    _rangeStart = min(start, _rangeEnd - 1);
                    _showRange();
                  }),
                ),
              ),
            ]),
          ),
        _reading(
          t,
          l10n.exportTimeReading(
            _clock(start),
            _clock(end - 1),
            _timecode(end - start, _compFps),
          ),
          key: const ValueKey('export-time-reading'),
        ),
      ],
    );
  }

  Widget _pictureGroup(LumitTheme t) {
    final (width, height) = _outputSize;
    final crop = _crop;
    final dim = !_picture;
    return _group(
      t,
      ExportSection.picture,
      l10n.exportGroupPicture,
      [
        _columns(
          _row(
            t,
            l10n.exportChannels,
            _why(
              _caps.alpha ? null : l10n.tipExportFormatLimit,
              dialogDropdown<bool>(
                t,
                id: 'export-channels',
                value: _alphaChannel,
                options: const [false, true],
                label: (alpha) => alpha
                    ? l10n.exportChannelsRgbAlpha
                    : l10n.exportChannelsRgb,
                onChanged: _caps.alpha
                    ? (a) => _edit(() {
                          _alphaChannel = a;
                          _straightAlpha = _caps.straightAlpha;
                        })
                    : null,
              ),
            ),
            dimmed: dim,
          ),
          _row(
            t,
            l10n.exportAlpha,
            _why(
              !_caps.alpha || !_caps.alphaMode
                  ? l10n.tipExportFormatLimit
                  : _alphaChannel
                      ? null
                      : l10n.tipExportNeedsAlpha,
              dialogDropdown<bool>(
                t,
                id: 'export-alpha',
                // A GIF always writes straight, so it says so.
                value: _caps.alpha && !_caps.alphaMode || _straightAlpha,
                options: const [false, true],
                label: (straight) => straight
                    ? l10n.exportAlphaStraight
                    : l10n.exportAlphaPremultiplied,
                onChanged: _caps.alpha && _caps.alphaMode && _alphaChannel
                    ? (s) => _edit(() => _straightAlpha = s)
                    : null,
              ),
            ),
            labelColumn: exportLabelColumnPaired,
            dimmed: dim,
          ),
        ),
        _columns(
          _row(t, l10n.exportDepth, _depthDropdown(t, 'export-depth'),
              dimmed: dim),
          _row(
            t,
            _dnxhrKind == null ? l10n.exportBitRate : l10n.exportQuality,
            _dnxhrKind == null
                ? _why(_caps.bitRate ? null : l10n.tipExportFormatLimit,
                    _bitRate(t))
                : _dnxhrChoices(t),
            labelColumn: exportLabelColumnPaired,
            dimmed: dim,
          ),
        ),
        if (!_limits)
        _columns(
          _row(
            t,
            l10n.exportBitRateEncoding,
            SizedBox(
              height: dialogControlHeight,
              child: _why(
                _caps.bitRate ? null : l10n.tipExportFormatLimit,
                BareDropdown<bool>(
                  key: const ValueKey('export-bitrate-encoding'),
                  value: _constantBitrate,
                  options: const [false, true],
                  label: (cbr) =>
                      cbr ? l10n.exportBitRateCbr : l10n.exportBitRateVbr,
                  onChanged: _caps.bitRate
                      ? (cbr) => _edit(() => _constantBitrate = cbr)
                      : null,
                ),
              ),
            ),
            dimmed: dim,
          ),
          _row(
            t,
            l10n.exportBitRateMaximum,
            SizedBox(
              height: dialogControlHeight,
              child: _caps.bitRate && !_autoBitrate && !_constantBitrate
                  ? DragValueField(
                      key: const ValueKey('export-bitrate-peak'),
                      // Blank takes half as much again as the bitrate.
                      value: _peak,
                      min: 0,
                      max: 800,
                      suffix: _peak == 0
                          ? null
                          : l10n.exportReadingVideoRate(''),
                      fill: t.surface0,
                      decimals: 1,
                      reading: _typedRate,
                      onChanged: (v) => _edit(() => _peak = v.toDouble()),
                    )
                  : _well(
                      t,
                      _constantBitrate || !_caps.bitRate
                          ? '—'
                          : l10n.exportBitRateMaximumAuto,
                      key: const ValueKey('export-bitrate-peak'),
                      tone: t.textDisabled,
                    ),
            ),
            labelColumn: exportLabelColumnPaired,
            dimmed: dim,
          ),
        ),
        if (_caps.gif) ..._gifRows(t, dim),
        _row(
          t,
          l10n.exportResize,
          Row(children: [
            HouseCheckbox(
              key: const ValueKey('export-resize'),
              value: _resize,
              onChanged: _picture ? (on) => _edit(() => _resize = on) : null,
            ),
            const SizedBox(width: 6),
            SizedBox(
              width: exportSizeWell,
              height: dialogControlHeight,
              child: _resize && _picture
                  ? DragValueField(
                      key: const ValueKey('export-resize-width'),
                      value: _resizeWidth,
                      min: 16,
                      max: 16384,
                      fill: t.surface0,
                      onChanged: (v) => _setResize(width: v.toInt()),
                      stageLive: false,
                      onChangeLive: (v) => _setResize(width: v.toInt()),
                    )
                  : _well(t, '$_resizeWidth',
                      key: const ValueKey('export-resize-width'),
                      tone: t.textDisabled),
            ),
            Padding(
              padding: const EdgeInsets.symmetric(horizontal: 6),
              child: Text('×', style: dialogMono(t)),
            ),
            SizedBox(
              width: exportSizeWell,
              height: dialogControlHeight,
              child: _resize && _picture
                  ? DragValueField(
                      key: const ValueKey('export-resize-height'),
                      value: _resizeHeight,
                      min: 16,
                      max: 16384,
                      fill: t.surface0,
                      onChanged: (v) => _setResize(height: v.toInt()),
                      stageLive: false,
                      onChangeLive: (v) => _setResize(height: v.toInt()),
                    )
                  : _well(t, '$_resizeHeight',
                      key: const ValueKey('export-resize-height'),
                      tone: t.textDisabled),
            ),
            const SizedBox(width: 8),
            Flexible(
              child: HouseCheckbox(
                key: const ValueKey('export-lock-aspect'),
                value: _lockAspect,
                label: l10n.exportLockAspect,
                onChanged:
                    _picture ? (on) => _edit(() => _lockAspect = on) : null,
              ),
            ),
          ]),
          dimmed: dim,
        ),
        if (_reshaped)
          _row(
            t,
            l10n.exportShape,
            Align(
              alignment: AlignmentDirectional.centerStart,
              child: Segment(tall: dialogControlHeight, children: [
                for (final (fill, name) in [
                  (false, l10n.exportShapeFit),
                  (true, l10n.exportShapeFill),
                ])
                  SegmentOption(
                    key: ValueKey('export-shape-${fill ? 'fill' : 'fit'}'),
                    active: _fill == fill,
                    focusable: true,
                    onTap: () => _edit(() => _fill = fill),
                    child: Text(name,
                        style: t.small.copyWith(
                            color: _fill == fill ? t.textPrimary : null)),
                  ),
              ]),
            ),
            dimmed: dim,
          ),
        if (_resize)
          _row(
            t,
            l10n.exportResizeQuality,
            SizedBox(
              height: dialogControlHeight,
              child: BareDropdown<String>(
                key: const ValueKey('export-resample'),
                value: _resample,
                options: const ['high', ''],
                label: (v) => v == 'high'
                    ? l10n.exportResampleHigh
                    : l10n.exportResampleFast,
                onChanged:
                    _picture ? (v) => _edit(() => _resample = v) : null,
              ),
            ),
            dimmed: dim,
          ),
        _row(
          t,
          l10n.exportCrop,
          Wrap(runSpacing: 6, crossAxisAlignment: WrapCrossAlignment.center,
              children: [
            _cropWell(t, 'top', l10n.exportCropTop, _cropTop,
                (v) => _cropTop = v, _compHeight),
            _cropWell(t, 'left', l10n.exportCropLeft, _cropLeft,
                (v) => _cropLeft = v, _compWidth),
            _cropWell(t, 'bottom', l10n.exportCropBottom, _cropBottom,
                (v) => _cropBottom = v, _compHeight),
            _cropWell(t, 'right', l10n.exportCropRight, _cropRight,
                (v) => _cropRight = v, _compWidth),
            Padding(
              padding: const EdgeInsetsDirectional.only(end: 12),
              child: HouseCheckbox(
                key: const ValueKey('export-use-region'),
                value: _useRegion,
                label: l10n.exportUseRegionOfInterest,
                onChanged:
                    _picture ? (on) => _edit(() => _useRegion = on) : null,
              ),
            ),
            Text(
              l10n.exportFinalSize('$width', '$height'),
              key: const ValueKey('export-final-size'),
              style: dialogMono(t)
                  .copyWith(color: _picture ? null : t.textDisabled),
              overflow: TextOverflow.ellipsis,
            ),
          ]),
          dimmed: dim,
        ),
        // Not while the group is dead: a reading of a frame nobody is writing
        // is the "this does nothing" line the disabled group already states.
        if (!dim &&
            crop != null &&
            (crop.width < _compWidth || crop.height < _compHeight))
          _reading(
            t,
            l10n.exportCropReading('${crop.width}', '${crop.height}'),
            key: const ValueKey('export-crop-reading'),
          ),
      ],
      dimmed: dim,
    );
  }

  /// Colour: the five built-in spaces this build transforms to, and — once the
  /// project names a colour config — every output space that config offers.
  /// The list a format offers is the format's own: a container that can state
  /// its colour carries all five built-ins, and a still — which states none —
  /// is offered only the space an untagged file is universally taken to be. A
  /// config's space rides on top of that list whatever the container can
  /// state, because an OCIO export is written untagged by design
  /// (docs/impl/ocio.md §5.2); what refuses it is the config, not the format,
  /// and `_colourRefused` is where that answer is.
  Widget _colourGroup(LumitTheme t) {
    final dim = !_picture;
    return _group(
      t,
      ExportSection.colour,
      l10n.exportGroupColour,
      [
        _row(
          t,
          l10n.exportColourSpace,
          dialogDropdown<String>(
            t,
            id: 'export-colour-space',
            value: _colourSpace,
            options: _colourOptions,
            label: _colourSpaceLabel,
            // The config's names are the user's own words and never go through
            // the label table; the heading over them is ours.
            group: (v) => widget.colour.spaces.contains(v) &&
                    !_caps.colourSpaces.contains(v)
                ? l10n.colourSpaceFromConfig
                : null,
            disabledReason: (v) => _colourRefused[v],
            onChanged: _colourOptions.length > 1
                ? (v) => _edit(() => _colourSpace = v)
                : null,
          ),
          dimmed: dim,
        ),
        _row(
          t,
          l10n.exportColourManagement,
          _dead(
            t,
            'export-ocio',
            widget.colour.path.isEmpty
                ? l10n.exportColourOcio
                : widget.colour.path,
            l10n.tipExportColourManagedBy,
          ),
          dimmed: dim,
        ),
        // A file written through a config's transform carries no reliable
        // primaries or transfer to state, so it is written untagged rather
        // than mis-tagged (docs/impl/ocio.md §5.2). Said here, where the
        // choice is made, since a file without a tag can come back looking
        // wrong.
        if (_colourFromConfig && _caps.colourSpaces.isNotEmpty)
          _warning(t, l10n.exportColourConfigUntagged,
              key: const ValueKey('export-colour-tagging')),
      ],
      dimmed: dim,
    );
  }

  List<String> get _colourOptions => [
        if (_caps.colourSpaces.isEmpty) _colourSpace,
        ..._caps.colourSpaces,
        if (_caps.colourSpaces.isNotEmpty && _format.key != 'exr')
          for (final space in widget.colour.spaces)
            if (!_caps.colourSpaces.contains(space)) space,
      ];

  /// Whether the chosen space came out of the project's colour config rather
  /// than the built-in family — which decides whether the file can be tagged
  /// at all. A built-in the *format* cannot state is a different matter, and
  /// the format's own reading says that.
  bool get _colourFromConfig =>
      widget.colour.loaded && widget.colour.spaces.contains(_colourSpace);

  /// A stored colour-space name in the words the row shows. An OCIO config's
  /// space is shown as it arrived — it is the user's own word, like a codec
  /// name, and needs no table of ours.
  String _colourSpaceLabel(String stored) => switch (stored) {
        '' => l10n.exportColourSpaceSrgb,
        'linear' => l10n.exportColourSpaceLinear,
        'rec709' => l10n.exportColourSpaceRec709,
        'rec2020' => l10n.exportColourSpaceRec2020,
        'display-p3' => l10n.exportColourSpaceDisplayP3,
        _ => stored,
      };

  /// Sound, and the mute case: a folder of stills carries none, so the group
  /// goes dead entire rather than offering four rows that write nothing.
  Widget _audioGroup(LumitTheme t) {
    final dim = !_caps.audio;
    final off = _audio || !_picture ? null : l10n.tipExportAudioOff;
    final live = _sounds;
    return _group(
      t,
      ExportSection.audio,
      l10n.exportGroupAudio,
      [
        _row(
          t,
          l10n.exportAudioRowLabel,
          Wrap(spacing: 6, runSpacing: 6, children: [
            SizedBox(
              width: exportAudioSourceWidth,
              height: dialogControlHeight,
              child: BareDropdown<bool>(
                key: const ValueKey('export-audio'),
                value: _audio || !_picture,
                options: const [true, false],
                label: (on) => on ? l10n.exportAudioAuto : l10n.exportAudioOff,
                onChanged:
                    _caps.audio && _picture
                        ? (on) => _edit(() => _audio = on)
                        : null,
              ),
            ),
            // The three sound settings. The rate resamples at the source
            // rather than after the mix; the width means something only for
            // the uncompressed forms, so AAC offers sixteen alone rather than
            // accepting a setting it cannot honour; and mono is the finished
            // stereo mix folded down, once.
            SizedBox(
              width: exportAudioRateWidth,
              height: dialogControlHeight,
              child: _why(
                off,
                BareDropdown<int>(
                  key: const ValueKey('export-audio-sample-rate'),
                  value: _audioSampleRate,
                  options: _caps.audioRates.isEmpty
                      ? _sampleRates
                      : _caps.audioRates,
                  label: _sampleRateLabel,
                  onChanged: _sounds
                      ? (r) => _edit(() => _audioSampleRate = r)
                      : null,
                ),
              ),
            ),
            SizedBox(
              width: exportAudioDepthWidth,
              height: dialogControlHeight,
              child: _why(
                off ??
                    (_caps.audioDepths.length > 1
                        ? null
                        : l10n.tipExportFormatLimit),
                BareDropdown<int>(
                  key: const ValueKey('export-audio-depth'),
                  value: _audioDepth,
                  options: _caps.audioDepths.length > 1
                      ? _caps.audioDepths
                      : const [16],
                  label: (d) => d >= 32
                      ? l10n.exportAudio32BitFloat
                      : d >= 24
                          ? l10n.exportAudio24Bit
                          : l10n.exportAudio16Bit,
                  onChanged: _sounds && _caps.audioDepths.length > 1
                      ? (d) => _edit(() => _audioDepth = d)
                      : null,
                ),
              ),
            ),
            SizedBox(
              width: exportAudioLayoutWidth,
              height: dialogControlHeight,
              child: _why(
                off,
                BareDropdown<int>(
                  key: const ValueKey('export-audio-layout'),
                  value: _audioChannels,
                  options: const [2, 1],
                  label: (c) =>
                      c == 1 ? l10n.exportAudioMono : l10n.exportAudioStereo,
                  onChanged: _sounds
                      ? (c) => _edit(() => _audioChannels = c)
                      : null,
                ),
              ),
            ),
            SizedBox(
              width: exportAudioBitRateWidth,
              height: dialogControlHeight,
              child: _why(
                off ??
                    (_caps.audioBitRate ? null : l10n.tipExportFormatLimit),
                BareDropdown<int>(
                  key: const ValueKey('export-audio-rate'),
                  value: _audioRate,
                  options: _audioRates,
                  label: (r) => l10n.exportReadingAudioRate('${r ~/ 1000}'),
                  onChanged: _caps.audioBitRate && _sounds
                      ? (r) => _edit(() => _audioRate = r)
                      : null,
                ),
              ),
            ),
          ]),
          dimmed: dim,
        ),
        if (exportSoundsOf(_format.key) case final sounds
            when sounds.length > 1)
          _row(
            t,
            l10n.exportAudioCodec,
            Align(
              alignment: AlignmentDirectional.centerStart,
              child: _why(
                off,
                dialogDropdown<String>(
                  t,
                  id: 'export-audio-codec',
                  width: exportAudioSourceWidth,
                  value: exportSoundOf(_format.key)!,
                  options: sounds,
                  label: _soundName,
                  onChanged: live
                      ? (sound) => _setFormat(_formatOf(exportFormatKey(
                          exportCodecOf(_format.key),
                          exportContainerOf(_format.key),
                          sound)!)!)
                      : null,
                ),
              ),
            ),
            dimmed: dim,
          ),
        _columns(
          _row(
            t,
            l10n.exportLoudness,
            Row(children: [
              Expanded(
                child: SizedBox(
                  height: dialogControlHeight,
                  child: _why(
                    off,
                    BareDropdown<Object?>(
                      key: const ValueKey('export-loudness'),
                      value: _loudnessPick,
                      options: [
                        null,
                        if (_compTarget != null) _targetPick,
                        ...loudnessPresets,
                        _customPick,
                      ],
                      label: _loudnessLabel,
                      onChanged: live ? _pickLoudness : null,
                    ),
                  ),
                ),
              ),
              if (_loudnessPick == _customPick) ...[
                const SizedBox(width: 6),
                SizedBox(
                  width: exportLoudnessWell,
                  height: dialogControlHeight,
                  child: live
                      ? DragValueField(
                          key: const ValueKey('export-loudness-lufs'),
                          value: _customLufs,
                          min: -40,
                          max: -5,
                          decimals: 1,
                          fill: t.surface0,
                          onChanged: (v) =>
                              _edit(() => _customLufs = v.toDouble()),
                        )
                      : _well(t, _customLufs.toStringAsFixed(1),
                          key: const ValueKey('export-loudness-lufs'),
                          tone: t.textDisabled),
                ),
              ],
            ]),
            dimmed: dim,
          ),
          _loudness == null
              ? null
              : _row(
                  t,
                  l10n.exportTruePeak,
                  Align(
                    alignment: AlignmentDirectional.centerStart,
                    child: SizedBox(
                      width: exportLoudnessWell,
                      height: dialogControlHeight,
                      child: live
                          ? DragValueField(
                              key: const ValueKey('export-true-peak'),
                              value: _truePeakDb,
                              min: -9,
                              max: 0,
                              decimals: 1,
                              suffix: ' ${l10n.unitSymbolDbtp}',
                              resetTo: presetTruePeakDb,
                              fill: t.surface0,
                              onChanged: (v) =>
                                  _edit(() => _truePeakDb = v.toDouble()),
                            )
                          : _well(
                              t,
                              '${_truePeakDb.toStringAsFixed(1)} '
                              '${l10n.unitSymbolDbtp}',
                              key: const ValueKey('export-true-peak'),
                              tone: t.textDisabled),
                    ),
                  ),
                  labelColumn: exportLabelColumnPaired,
                  dimmed: dim,
                ),
        ),
        if (_hasBus && widget.list == null)
          _row(
            t,
            l10n.exportStems,
            _why(
              _on.isEmpty ? off : l10n.tipExportAlsoRemote,
              _tick(
                  t,
                  'export-stems',
                  l10n.exportStemsEach,
                  _stems && _on.isEmpty,
                  live && _on.isEmpty
                      ? (on) => _edit(() => _stems = on)
                      : null),
            ),
            dimmed: dim,
          ),
      ],
      dimmed: dim,
    );
  }

  String _loudnessLabel(Object? pick) => switch (pick) {
        final double lufs => loudnessTargetLabel(lufs),
        _targetPick => l10n.exportLoudnessTarget(
            loudnessTargetLabel(_compTarget?.lufs ?? 0)),
        _customPick => l10n.custom,
        _ => l10n.off,
      };

  /// A loudness picked off the list. The comp's target brings its own true
  /// peak with it.
  void _pickLoudness(Object? pick) => _edit(() {
        _loudnessPick = pick;
        if (_compTarget case final target? when pick == _targetPick) {
          _truePeakDb = target.truePeakDb;
        }
      });

  /// Metadata: an ordered key/value set, because the order lands in the file
  /// and an export is deterministic. The five classic fields lead, named; a
  /// field of one's own carries FFmpeg's own key in a well beside its value.
  /// A container with nowhere to keep metadata leaves the whole group dead,
  /// the same way a sound file leaves Picture dead.
  Widget _metadataGroup(LumitTheme t) {
    final dim = !_caps.metadata;
    return _group(
      t,
      ExportSection.metadata,
      l10n.exportGroupMetadata,
      [
        for (final (index, field) in _metadata.indexed)
          _row(
            t,
            field.label ?? '',
            dimmed: dim,
            Row(children: [
              if (field.name case final name?) ...[
                SizedBox(
                  width: exportMetadataNameWidth,
                  child: _caps.metadata
                      ? HouseTextField(
                          key: ValueKey<String>('export-metadata-name-$index'),
                          controller: name,
                          width: exportMetadataNameWidth,
                          fill: t.surface0,
                          onSubmitted: (_) => _edit(() {}),
                          submitOnLostFocus: true,
                        )
                      : _well(t, name.text,
                          key: ValueKey<String>('export-metadata-name-$index'),
                          tone: t.textDisabled),
                ),
                const SizedBox(width: 6),
              ],
              Expanded(
                child: _caps.metadata
                    ? HouseTextField(
                        key: ValueKey<String>('export-metadata-$index'),
                        controller: field.value,
                        width: double.infinity,
                        fill: t.surface0,
                        onSubmitted: (_) => _edit(() {}),
                        submitOnLostFocus: true,
                      )
                    : _well(t, field.value.text,
                        key: ValueKey<String>('export-metadata-$index'),
                        tone: t.textDisabled),
              ),
              const SizedBox(width: 6),
              SizedBox(
                height: dialogControlHeight,
                child: HouseButton(
                  key: ValueKey<String>('export-metadata-remove-$index'),
                  onPressed: _caps.metadata
                      ? () => _edit(() {
                            _metadata.removeAt(index).dispose();
                          })
                      : null,
                  child: Text(l10n.exportMetadataRemove, style: t.body),
                ),
              ),
            ]),
          ),
        _row(
          t,
          '',
          dimmed: dim,
          Row(children: [
            SizedBox(
              height: dialogControlHeight,
              child: HouseButton(
                key: const ValueKey('export-metadata-add'),
                onPressed: _caps.metadata
                    ? () => _edit(() => _metadata
                        .add(_MetaField.own('field_${_metadata.length + 1}')))
                    : null,
                child: Text(l10n.exportMetadataAdd, style: t.body),
              ),
            ),
          ]),
        ),
      ],
      dimmed: dim,
    );
  }

  Widget _group(
    LumitTheme t,
    ExportSection section,
    String title,
    List<Widget> rows, {
    bool dimmed = false,
  }) {
    // A warning in a shut fold would never be read, so the fold is held
    // open, and its twirl does nothing until the warning is.
    final held = section == ExportSection.composition && _unread.isNotEmpty;
    final open = held || exportOpenSections.contains(section);
    return _why(
      // A dead group answers no pointer, so it says why once for all its
      // rows. Only three things leave a group dead, one per kind of group.
      !dimmed
          ? null
          : switch (section) {
              ExportSection.audio => l10n.tipExportNoSound,
              ExportSection.metadata => l10n.tipExportNoMetadata,
              _ => l10n.tipExportNoPicture,
            },
      dialogFold(
        t,
        title: title,
        reading: dimmed ? '' : _foldReading(section),
        readingAt: exportLabelColumn + exportRowGap,
        open: open,
        dimmed: dimmed,
        onToggle: held
            ? null
            : () => setState(() {
                  open
                      ? exportOpenSections.remove(section)
                      : exportOpenSections.add(section);
                }),
        rows: rows,
        key: ValueKey<String>('export-group-${section.name}'),
      ),
    );
  }

  Widget _row(LumitTheme t, String label, Widget control,
          {double labelColumn = exportLabelColumn, bool dimmed = false}) =>
      dialogRow(
        t,
        label,
        control,
        labelColumn: widget.host == null ? labelColumn : exportLabelColumn,
        gap: exportRowGap,
        minHeight: exportRowHeight,
        dimmed: dimmed,
      );

  Widget _columns(Widget? left, Widget? right) => widget.host != null
      ? Column(crossAxisAlignment: CrossAxisAlignment.stretch, children: [
          if (left != null) left,
          if (right != null) right,
        ])
      : Row(
        children: [
          Expanded(child: left ?? const SizedBox.shrink()),
          const SizedBox(width: exportColumnGap),
          Expanded(child: right ?? const SizedBox.shrink()),
        ],
      );

  static const double _numberWidth = 92;

  static String _megabits(num rate) => rate >= 10
      ? '${rate.round()}'
      : rate
          .toStringAsFixed(rate >= 0.1 ? 1 : 2)
          .replaceFirst(RegExp(r'\.0+$'), '');

  static String _typed(num value) =>
      value.toStringAsFixed(1).replaceFirst(RegExp(r'\.0$'), '');

  static String _typedRate(num rate) =>
      rate == 0 ? '0' : l10n.exportReadingVideoRate(_typed(rate));

  String? get _dnxhrKind => _dnxhrKinds[exportCodecOf(_format.key)];

  Widget _dnxhrChoices(LumitTheme t) => Align(
        alignment: AlignmentDirectional.centerStart,
        child: FittedBox(
          fit: BoxFit.scaleDown,
          child: Segment(tall: dialogControlHeight, children: [
            for (final MapEntry(key: codec, value: name) in _dnxhrKinds.entries)
              SegmentOption(
                key: ValueKey('export-$codec'),
                active: name == _dnxhrKind,
                focusable: true,
                onTap: () => _setFormat(_formatOf(exportFormatKey(
                    codec,
                    exportContainerOf(_format.key),
                    _ownSound(_format.key))!)!),
                child: Text(name,
                    style: t.small.copyWith(
                        color: name == _dnxhrKind ? t.textPrimary : null)),
              ),
          ]),
        ),
      );

  Widget _bitRate(LumitTheme t) {
    Widget option(String id, String name, bool on, VoidCallback pick) =>
        SegmentOption(
          key: ValueKey('export-bitrate-$id'),
          active: on && _caps.bitRate,
          focusable: true,
          onTap: () => _caps.bitRate ? _edit(pick) : null,
          child: Text(name,
              style: t.small
                  .copyWith(color: on && _caps.bitRate ? t.textPrimary : null)),
        );
    final own = !_autoBitrate && !_limits;
    return Wrap(
      spacing: 8,
      runSpacing: exportRowGap,
      crossAxisAlignment: WrapCrossAlignment.center,
      children: [
        FittedBox(
          fit: BoxFit.scaleDown,
          child: Segment(tall: dialogControlHeight, children: [
            option('auto', l10n.exportBitRateAuto, _autoBitrate && !_limits, () {
              _autoBitrate = true;
              _hasMaxSize = false;
            }),
            option('custom', l10n.custom, own, () {
              if (_bitrate == 0) _bitrate = _bitrateBps / 1e6;
              _autoBitrate = _hasMaxSize = false;
            }),
            if (_caps.video && !kIsWeb)
              option('max', l10n.exportMaxSize, _limits, () {
                _autoBitrate = _hasMaxSize = true;
              }),
          ]),
        ),
        if (!own || !_caps.bitRate)
          if (_limits)
            SizedBox(
              width: _numberWidth,
              height: dialogControlHeight,
              child: Semantics(
                label: l10n.exportFileSize,
                child: DragValueField(
                  key: const ValueKey('export-max-size'),
                  value: _maxSize,
                  min: 0.5,
                  max: 4000,
                  speed: 0.5,
                  decimals: 1,
                  reading: (v) => '${_typed(v)} ${l10n.unitMb}',
                  suffix: l10n.unitMb,
                  fill: t.surface0,
                  onChanged: (v) => _edit(() => _maxSize = v.toDouble()),
                ),
              ),
            )
          else
            Text(
              _bitrateBps > 0
                  ? l10n.exportReadingVideoRate(_megabits(_bitrateBps / 1e6))
                  : '—',
              key: const ValueKey('export-bitrate'),
              style: dialogMono(t).copyWith(color: t.textMuted),
            )
        else
          SizedBox(
            width: _numberWidth,
            height: dialogControlHeight,
            child: DragValueField(
              key: const ValueKey('export-bitrate'),
              value: _bitrate,
              min: 0,
              max: 400,
              speed: 0.5,
              decimals: 1,
              reading: _typedRate,
              suffix:
                  _bitrate == 0 ? null : l10n.exportReadingVideoRate(''),
              fill: t.surface0,
              onChanged: (v) => _edit(() {
                _bitrate = v.toDouble();
                _peak = 0;
              }),
            ),
          ),
      ],
    );
  }

  Widget _tick(LumitTheme t, String id, String label, bool value,
          ValueChanged<bool>? onChanged) =>
      HouseCheckbox(
        key: ValueKey<String>(id),
        value: value,
        label: label,
        onChanged: onChanged,
      );

  /// A control the engine cannot back: the drawing's own face, drawn dead, with
  /// a reason on hover. Not absent — the drawing shows it — and not live, which
  /// would be a switch that wrote nothing.
  Widget _dead(LumitTheme t, String id, String label, String reason) =>
      LumitTooltip(
        message: reason,
        child: dialogDropdown<String>(
          t,
          id: id,
          value: label,
          options: [label],
          label: (v) => v,
          onChanged: null,
        ),
      );

  /// A control with the reason it is dead on hover, or the control alone when
  /// it is live. A greyed list with no reason reads as a fault. The reasons
  /// are two words each, which is all a tooltip is allowed here.
  Widget _why(String? reason, Widget control) => reason == null
      ? control
      : LumitTooltip(message: reason, child: control);

  Widget _depthDropdown(LumitTheme t, String id) => _why(
        _caps.depths.length > 1 ? null : l10n.tipExportFormatLimit,
        dialogDropdown<int>(
          t,
          id: id,
          value: _depth,
          options: _caps.depths.isEmpty
              ? [_depth]
              : _caps.depths.map((d) => d.toInt()).toList(),
          label: _depthLabel,
          onChanged:
              _caps.depths.length > 1 ? (d) => _edit(() => _depth = d) : null,
        ),
      );

  // OpenEXR carries floats and nothing else, so its 16 is half floats
  // rather than sixteen-bit codes and it offers a 32 the others do
  // not. Naming those by their depth alone keeps the row honest
  // without a second word for what is already an established
  // abbreviation.
  String _depthLabel(int d) => switch (exportCodecOf(_format.key)) {
        'exr' || 'exr_still' => l10n.bitsPerChannel('$d'),
        'av1' when d >= 16 => l10n.exportDepth10,
        _ => d >= 16 ? l10n.exportDepth16 : l10n.exportDepth8,
      };

  /// One crop inset: its mark and its well, in pixels at composition size.
  Widget _cropWell(LumitTheme t, String id, String mark, int value,
          ValueChanged<int> set, int limit) =>
      Row(mainAxisSize: MainAxisSize.min, children: [
        Padding(
          padding: const EdgeInsetsDirectional.only(end: 4),
          child: Text(mark,
              style: dialogMono(t)
                  .copyWith(color: _picture ? null : t.textDisabled)),
        ),
        SizedBox(
          width: exportCropWell,
          height: dialogControlHeight,
          // A sound file has nothing to crop, so the well is a reading rather
          // than a control — the same dead face the auto bitrate wears.
          child: _picture
              ? DragValueField(
                  key: ValueKey<String>('export-crop-$id'),
                  value: value,
                  min: 0,
                  max: (limit - 1).clamp(0, 16384),
                  fill: t.surface0,
                  onChanged: (v) => _edit(() => set(v.toInt())),
                )
              : _well(t, '$value',
                  key: ValueKey<String>('export-crop-$id'),
                  tone: t.textDisabled),
        ),
        const SizedBox(width: 6),
      ]);

  /// A recessed box holding something the user did not type — a chosen path,
  /// or a number this row is not offering to change.
  /// [lead] is a quiet word before [text], where a path's folder would be.
  Widget _well(LumitTheme t, String text,
      {Key? key, Color? tone, String? tip, String? lead}) {
    final words = MiddleEllipsis(
      text,
      style: t.mono.copyWith(fontSize: 11, color: tone ?? t.textPrimary),
      tip: tip,
    );
    return Container(
      key: key,
      height: dialogControlHeight,
      alignment: AlignmentDirectional.centerStart,
      padding: const EdgeInsets.symmetric(horizontal: 8),
      decoration: t.m.wellFace(),
      child: lead == null
          ? words
          : Row(children: [
              Text(lead, style: t.small.copyWith(color: t.textMuted)),
              const SizedBox(width: 8),
              Expanded(child: words),
            ]),
    );
  }

  Widget _footageGroup(LumitTheme t) {
    final share = context.read<LumitState>().share;
    final everyone = _lacking.every((l) => l.holders.isNotEmpty);
    final able = [
      if (everyone)
        for (final person in share.others)
          if (_lacking.every((l) => l.holders.contains(person.id))) person.id,
    ];
    final bytes = _lacking.fold<int>(0, (sum, l) => sum + l.bytes.toInt());
    final megabytes = (bytes / (1 << 20)).ceil();
    return dialogGroup(t, l10n.exportFootageGroup, [
      _row(
        t,
        l10n.exportFootage,
        dialogDropdown<int>(
          t,
          id: 'export-footage',
          value: _footage,
          options: [
            if (everyone) ...[_footageFrames, _footageOriginals],
            ...able,
            _footageAsItIs,
          ],
          label: (choice) => switch (choice) {
            _footageFrames => l10n.exportFootageFrames,
            _footageOriginals => l10n.exportFootageOriginals(megabytes),
            _footageAsItIs => l10n.exportFootageStandIns,
            final person => l10n.exportFootageOn(
                share.nameOf(person) ?? l10n.shareDefaultName),
          },
          onChanged: _waiting != null
              ? null
              : (choice) => setState(() => _footage = choice),
        ),
      ),
      _warning(t, l10n.exportFootageCount(_lacking.length)),
    ]);
  }

  /// Give up waiting on footage or on someone else's export. What has
  /// arrived is kept, and an export already asked of someone carries on
  /// there: its file still comes back.
  void _stopWaiting() {
    _waitTimer?.cancel();
    _waitTimer = null;
    if (_footage < 0) context.read<LumitState>().share.cancelFetch();
    _jobs.clear();
    widget.list?.busy = false;
    if (mounted) setState(() => _waiting = null);
  }

  void _queueWithFootage(String path,
      {required bool start, ExportJob? job}) {
    final app = context.read<LumitState>();
    final comp = job?.group.comp ?? widget.comp;
    final spec = job?.spec ?? _spec;
    try {
      if (_footage >= 0) {
        comp.shareAskExport(to: _footage, spec: spec, path: path);
      } else {
        comp.shareFetchExport(
            spec: spec,
            path: path,
            parts: _footage == _footageFrames,
            start: start);
        if (job != null) widget.list!.expect(job);
      }
    } catch (error) {
      _jobs.clear();
      widget.list?.busy = false;
      setState(() => _refused = '$error');
      return;
    }
    if (job == null) _used();
    setState(() {
      _refused = null;
      _waiting = l10n.exportFootageStarting;
    });
    _waitTimer?.cancel();
    _waitTimer = Timer.periodic(const Duration(milliseconds: 300),
        (_) => _watchFootage(app, start: start));
  }

  void _watchFootage(LumitState app, {required bool start}) {
    if (!mounted) return;
    int percent(int done, int total) =>
        total == 0 ? 0 : (done * 100 / total).round();
    void failed(String why) {
      _waitTimer?.cancel();
      _jobs.clear();
      widget.list?.busy = false;
      setState(() {
        _waiting = null;
        _refused = why;
      });
    }

    final String text;
    if (_footage >= 0) {
      final who = app.share.nameOf(_footage) ?? l10n.shareDefaultName;
      switch (app.share.asking()) {
        case BridgeShareAsking_Idle() || BridgeShareAsking_Waiting():
          text = l10n.exportRemoteWaiting(who);
        case BridgeShareAsking_Running(:final frame, :final total):
          text = l10n.exportRemoteRunning(who, frame.toInt(), total.toInt());
        case BridgeShareAsking_Fetching(:final done, :final total):
          text = l10n.exportRemoteFetching(percent(done, total));
        case BridgeShareAsking_Done(:final path):
          _waitTimer?.cancel();
          app.postNotice(l10n.exportRemoteDone(_leaf(path)), done: true);
          setState(() => _waiting = null);
          if (widget.list != null) return _nextJob(start);
          return widget.onClose();
        case BridgeShareAsking_Failed(:final why):
          return failed(switch (why) {
            'refused' => l10n.exportRemoteRefused(who),
            'lacking' => l10n.exportRemoteLacking(who),
            _ => l10n.exportRemoteStopped(who),
          });
      }
    } else {
      switch (app.share.fetching()) {
        case BridgeShareFetching_Idle():
          text = l10n.exportFootageStarting;
        case BridgeShareFetching_Working(:final done, :final total):
          text = total == 0
              ? l10n.exportFootageMaking
              : l10n.exportFootageFetching(percent(done, total));
        case BridgeShareFetching_Queued():
          _waitTimer?.cancel();
          if (start) statusLineExportStarted.value++;
          setState(() => _waiting = null);
          if (widget.list != null) {
            widget.host!.exportSession.refresh();
            return _nextJob(start);
          }
          return _queued();
        case BridgeShareFetching_Failed():
          return failed(l10n.exportFootageFailed);
      }
    }
    if (text != _waiting) setState(() => _waiting = text);
  }

  Widget _reading(LumitTheme t, String text, {Key? key}) => Padding(
        padding: const EdgeInsetsDirectional.only(
            start: exportLabelColumn + exportRowGap, top: 2, bottom: 4),
        child: Text(text, key: key, style: dialogMono(t)),
      );

  Widget _warning(LumitTheme t, String text, {Key? key}) => Padding(
        padding: const EdgeInsetsDirectional.only(
            start: exportLabelColumn + exportRowGap, top: 2, bottom: 4),
        child: Text(text, key: key, style: t.small),
      );

  /// A sample rate in the drawing's own face — three fixed readings rather
  /// than a formatted number, so the list reads as one column of kHz.
  String _sampleRateLabel(int hz) => switch (hz) {
        44100 => l10n.exportAudio44k,
        96000 => l10n.exportAudio96k,
        _ => l10n.exportAudio48k,
      };

  String _qualityLabel(int divisor) => switch (divisor) {
        1 => l10n.exportQualityFull,
        2 => l10n.exportQualityHalf,
        3 => l10n.exportQualityThird,
        _ => l10n.exportQualityQuarter,
      };

  void _setFormat(_Format format) => _edit(() {
        _format = format;
        _fit();
        _retypePath();
      });

  void _fit() {
    final caps = exportFormatCaps(codec: _format.key);
    if (!caps.alpha) _alphaChannel = false;
    if (exportCodecOf(_format.key) == 'hap_alpha') _alphaChannel = true;
    if (caps.straightAlpha != _caps.straightAlpha) {
      _straightAlpha = caps.straightAlpha;
    }
    if (_captions == BridgeCaptionsOut.embed && !caps.subtitles) {
      _captions = BridgeCaptionsOut.burn;
    }
    int held(List<int> offered, int now) => offered.isEmpty
        ? now
        : offered.lastWhere((v) => v <= now, orElse: () => offered.first);
    _depth = held(caps.depths, _depth);
    _audioDepth = held(caps.audioDepths, _audioDepth);
    if (caps.audioRates.isNotEmpty &&
        !caps.audioRates.contains(_audioSampleRate)) {
      _audioSampleRate = 48000;
    }
    if (caps.colourSpaces.isNotEmpty &&
        !caps.colourSpaces.contains(_colourSpace) &&
        (_format.key == 'exr' || !_colourFromConfig)) {
      _colourSpace = '';
    }
  }

  void _retypePath() {
    // A chosen path keeps its stem but not its extension — `shot.mp4` as a
    // PNG sequence would write `shot.mp4.00001`-shaped nonsense.
    _path = _path?.replaceFirst(
        RegExp(r'\.[A-Za-z0-9]+$'), '.${_format.extension}');
  }

  void _readPresets([String? used]) =>
      _presets = exportPresetList(comp: widget.comp, used: used ?? _preset);

  String? _presetReason(String name) =>
      _presets.reason(name, silent: _faults?.silent ?? false);

  BridgeExportSpec? _presetSpec(String name) =>
      presetFor(widget.comp, name);

  void _refit() {
    final was = _base;
    final now = _presetSpec(was?.preset ?? '');
    if (was == null || now == null) return;
    _base = now;
    if ((_ownRate ? _fps : 0) == was.fps) _takeRate(now);
    final size = _resize ? (_resizeWidth, _resizeHeight) : (0, 0);
    if (_divisor == 1 && size == (was.width, was.height)) _takeSize(now);
  }

  void _takeRate(BridgeExportSpec from) {
    _ownRate = from.fps > 0;
    _fps = _ownRate ? from.fps : _compFps;
  }

  void _takeSize(BridgeExportSpec from) {
    _divisor = 1;
    _resize = from.width > 0 && from.height > 0;
    _resizeWidth = _resize ? from.width : _compWidth;
    _resizeHeight = _resize ? from.height : _compHeight;
    _aspect = _resizeWidth / _resizeHeight;
  }

  /// A preset fills every field it names — it is the whole settings payload,
  /// not a stamp on three of them.
  void _applyPreset(String name) {
    if (name.isEmpty) {
      _change(() => _preset = '');
      return;
    }
    final stored = _presetSpec(name);
    if (stored == null) {
      _change(() => _preset = name);
      return;
    }
    _takeStored(stored);
  }

  void _takeStored(BridgeExportSpec stored,
      {bool exact = false, BridgeExportSpec? base}) {
    final list = widget.list;
    if (list == null) return _takeSpec(stored, exact: exact, base: base);
    final rows = exportSpecRows(spec: stored);
    _beside = rows.skip(1).toList();
    final file = widget.file!;
    _takeSpec(
        _ready && list.groupOf(file).files.length > 1
            ? exportSpecShared(from: _spec, onto: rows.first.spec)
            : rows.first.spec,
        exact: exact,
        base: base);
    _addBeside();
  }

  bool _ready = false;
  List<ExportJob> _jobs = [];
  List<ExportFile> _going = const [];
  List<BridgeExportFile> _beside = const [];

  void _openFile() {
    final list = widget.list;
    final file = widget.file;
    if (list == null || file == null) return;
    final draft = file.draft;
    if (draft != null || list.groupOf(file).lead != null) {
      _takeBack(draft ?? list.joining(file, _draft));
    }
    _metadata.addAll(file.unfilled.map(_MetaField.own));
    _dirty = false;
    _ready = true;
    list.asked = widget.asked;
    _change(() {});
    draft == null ? _addBeside() : _beside = const [];
  }

  void _addBeside() {
    final list = widget.list;
    final file = widget.file;
    if (!_ready || list == null || file == null) return;
    final rows = _beside;
    _beside = const [];
    var after = file;
    for (final row in rows) {
      final next = ExportFile(
          name: row.name.isEmpty ? '' : '${list.usual}${row.name}');
      next.draft = list.joining(file, (
        spec: row.spec,
        base: null,
        path: null,
        over: null,
        span: _span,
        range: _spanRange,
        divisor: 1,
        on: _on,
        stays: _stays,
      ));
      list.add(next, after: after, pick: false);
      after = next;
    }
  }

  @override
  void ending(String extension) {
    if (extension == _format.extension) return;
    if (!_lone && exportContainers.contains(extension)) {
      _setFormat(_formatOf(exportInContainer(_format.key, extension,
          clear: _seeThrough || _alphaChannel))!);
      return;
    }
    final to = (_lone ? _loneFormats : _formats)
        .where((f) =>
            f.extension == extension &&
            (!_lone || f.type == _format.type) &&
            _offers(f))
        .firstOrNull;
    if (to != null) _setFormat(to);
  }

  /// Fill every field a preset carries from [stored], its name included.
  /// [exact] for settings already used, which name their loudness.
  void _takeSpec(BridgeExportSpec stored,
      {bool exact = false, BridgeExportSpec? base}) {
    _change(() {
      _preset = stored.preset;
      _base = base ?? _presetSpec(stored.preset);
      _at = max(0, stored.rangeStartFrame);
      _format = _formatOf(stored.codec) ?? _formats.first;
      if (!exact) _retypePath();
      _takeSize(stored);
      _bitrate = stored.bitrateMbps;
      _peak = stored.peakMbps;
      _autoBitrate = stored.bitrateAuto;
      _constantBitrate = stored.constantBitrate;
      _hasMaxSize = stored.maxBytes > 0;
      if (_hasMaxSize) _maxSize = stored.maxBytes / 1e6;
      _takeRate(stored);
      _audio = stored.includeAudio;
      _audioRate = stored.audioBitRate.toInt();
      // A preset written before these fields existed carries the defaults the
      // engine fills in, so applying one is never a way to lose a setting.
      _audioSampleRate = stored.audioRate == 0 ? 48000 : stored.audioRate;
      _audioDepth = stored.audioDepth >= 32
          ? 32
          : stored.audioDepth >= 24
              ? 24
              : 16;
      _audioChannels = stored.audioChannels == 1 ? 1 : 2;
      final loudness = stored.loudness;
      _loudnessPick = switch (loudness?.lufs) {
        null => null,
        final lufs when lufs == _compTarget?.lufs => _targetPick,
        final lufs when loudnessPresets.contains(lufs) => lufs,
        _ => _customPick,
      };
      if (loudness != null) {
        _truePeakDb = loudness.truePeakDb;
        if (_loudnessPick == _customPick) _customLufs = loudness.lufs;
      }
      _stems = stored.stems;
      for (final also in _also) {
        also.suffix.dispose();
      }
      _also
        ..clear()
        ..addAll([for (final a in stored.also) _Also(a.codec, a.suffix, a.spec)]);
      _colourSpace = stored.colourSpace;
      _resample = stored.resample;
      _fill = stored.fill;
      _renderGuides = stored.renderGuides;
      _captions = stored.captions;
      _motionBlur = stored.motionBlur;
      _retimeBlend = stored.retimeBlend;
      _useProxies = stored.useProxies;
      _depth = stored.depth;
      _alphaChannel = stored.alphaChannel;
      _straightAlpha = stored.straightAlpha;
      _gifDither = stored.gifDither;
      _gifPalettePerFrame = stored.gifPalettePerFrame;
      _gifPlays = stored.gifPlays;
      _cropTop = stored.cropTop;
      _cropLeft = stored.cropLeft;
      _cropBottom = stored.cropBottom;
      _cropRight = stored.cropRight;
      _quality = stored.qualityDivisor;
      _effects = stored.effects;
      _honourSolo = stored.honourSolo;
    });
  }

  /// Fill in the destination the defaults store asks for, so a person who
  /// always writes to the same place opens the dialog with a file name already
  /// in the Destination row.
  ///
  /// *Ask* leaves it empty, which is what the dialog has always done, and so
  /// does *beside the project* for a project never saved.
  void _seedDestination(BridgeExportDefaults defaults) {
    String? project;
    try {
      project = widget.project?.path();
    } catch (_) {
    }
    _path = exportDefaultPath(defaults,
            preset: _preset,
            compName: _compName,
            codec: _format.key,
            projectPath: project) ??
        _path;
    if (kIsWeb) {
      _path ??= exportDefaultName(
              preset: _preset,
              compName: _compName,
              template: defaults.filenameTemplate)
          .replaceFirst(RegExp(r'\.[A-Za-z0-9]+$'), '.${_format.extension}');
    }
  }

  BridgeExportOpening get _opening => BridgeExportOpening(
        spec: _settings(asPreset: true),
        base: _base?.preset ?? '',
        resolution: _resize ? 1 : _divisor,
      );

  void _used() {
    if (_lone) return;
    widget.comp.exportRemember(opening: _opening, asDefault: false).ignore();
  }

  Future<void> _setAsDefault() async {
    String? refused;
    try {
      await widget.comp.exportRemember(opening: _opening, asDefault: true);
    } catch (error) {
      refused = '$error';
    }
    if (mounted) setState(() => _refused = refused);
  }

  void _nameAPreset(String name) => setState(() {
        _refused = null;
        _naming = true;
        _presetName.text = name;
      });

  void _savePreset() {
    final name = _presetName.text.trim();
    if (name.isEmpty) return;
    try {
      exportPresetSave(
          name: name, spec: _settings(asPreset:true));
    } catch (error) {
      setState(() => _refused = '$error');
      return;
    }
    setState(() {
      _naming = false;
      _refused = null;
      _readPresets(name);
    });
    _applyPreset(name);
  }

  void _deletePreset() {
    try {
      exportPresetDelete(name: _preset);
    } catch (error) {
      setState(() => _refused = '$error');
      return;
    }
    setState(() {
      _naming = false;
      _refused = null;
      _preset = '';
      _base = null;
      _readPresets();
    });
  }

  void _setResize({int? width, int? height}) => _edit(() {
        _resizeWidth = width ?? _resizeWidth;
        _resizeHeight = height ?? _resizeHeight;
        if (!_lockAspect) {
          _aspect = _resizeWidth / _resizeHeight;
        } else if (width != null) {
          _resizeHeight = (width / _aspect).round().clamp(16, 16384);
        } else {
          _resizeWidth = (_resizeHeight * _aspect).round().clamp(16, 16384);
        }
      });

  Future<void> _choose() async {
    final picker = widget.picker;
    final path = picker != null
        ? await picker()
        : await pickExportSaveLocation(
            'export.${_format.extension}',
            extension: _format.extension,
            label: _videoFile ? l10n.exportTypeVideo : _format.pickerLabel,
            also: _lone ? const [] : _videoContainers,
            numbered: _format.type == ExportOutputType.imageSequence,
          );
    if (path == null) return;
    final typed = path.split('.').last.toLowerCase();
    _edit(() {
      if (!_lone &&
          typed != _format.extension &&
          exportContainers.contains(typed)) {
        _format = _formatOf(exportInContainer(_format.key, typed,
            clear: _seeThrough || _alphaChannel))!;
        _fit();
      }
      _path = path;
      _over = !_images &&
              !_captionsBeside &&
              !_stems &&
              _also.isEmpty &&
              _taken(path)
          ? _target
          : null;
    });
  }

  /// Queue the export, and show the queue. A refusal — a spec the encoder will
  /// not take — is shown above the footer, rather than swallowed.
  Future<void> _queue({required bool start}) async {
    final path = await _where();
    if (path == null || !mounted) return;
    setState(() {
      _refused = null;
      _addon = null;
    });
    if (_lacking.isNotEmpty && _footage != _footageAsItIs) {
      return _queueWithFootage(path, start: start);
    }
    try {
      widget.comp.queueExport(spec: _spec, path: path, start: start);
    } catch (error) {
      // Which refusal this is, is read off the engine rather than off the
      // error: a `BridgeError` reaches Dart as an opaque handle whose kind
      // cannot be read. The pre-flight turns an export away for one reason a
      // person can act on, a layer whose Flow engine names a model this machine
      // cannot run (docs/impl/addons.md §6.3), so the question put back to the
      // engine is the one the pre-flight asked, over this composition. Asking
      // the machine instead would call every blank path and every lost comp an
      // addon problem, on the usual machine with no addons installed.
      final addon = widget.comp.addonNeeded(spec: _spec);
      setState(() {
        _addon = addon;
        _refused = addon != null ? l10n.importAddonMissing : '$error';
      });
      return;
    }
    _used();
    final over = widget.host?.exportSession.over;
    _overwrites ? over?.add(widget.comp) : over?.remove(widget.comp);
    if (start) statusLineExportStarted.value++;
    _queued();
  }

  /// Added to the queue, so show it.
  void _queued() {
    if (widget.host case final ui?) revealExportPanel(ui, Panel.exportQueue);
    widget.onClose();
    if (mounted) _change(() {});
  }

  /// Where the file goes, asked for when nothing is chosen yet. Null for none.
  Future<String?> _where() async {
    if (_path == null) await _choose();
    if (!mounted) return null;
    return _free;
  }

  Future<void> _send() async {
    final path = _stays ? _stayingName : await _where();
    if (path == null || !mounted) return;
    final app = context.read<LumitState>();
    if (app.relinking && !await app.settleRelinks() || !mounted) return;
    try {
      widget.comp.remoteSend(
          computer: _on == '*' ? '' : _on,
          spec: _spec,
          path: path,
          lands: _stays ? BridgeRemoteLands.worker : BridgeRemoteLands.sender);
    } catch (_) {
      // The one refusal a send has of its own is that no computer can take it.
      setState(() => _refused = l10n.remoteNoComputer);
      return;
    }
    exportLastComputer = _on;
    _used();
    // Wake the status line, which follows a sent export as it does one here.
    statusLineExportStarted.value++;
    _queued();
  }

  /// The account's other computers, and how each stands for this export,
  /// read off the engine. Asking how one stands asks it, when it hasn't been
  /// since the project changed, so it is asked as the dialogue opens and has
  /// its answer by the time the list is.
  void _readComputers() {
    _computers = remoteComputers();
    _fits = {
      for (final c in _computers)
        if (c.online && c.takes) c.id: widget.comp.remoteFit(computer: c.id),
    };
    if ((_on == '*' && _computers.length < 2) ||
        (_on.isNotEmpty &&
            _on != '*' &&
            !_computers.any((c) => c.id == _on))) {
      _on = '';
      _stays = false;
    }
  }

  /// Read again each second while another computer is chosen, so the footer
  /// follows it: checked, away, back.
  void _watchComputers() {
    _computersTimer?.cancel();
    _computersTimer = _on.isEmpty
        ? null
        : Timer.periodic(const Duration(seconds: 1), (_) {
            if (mounted) setState(_readComputers);
          });
  }

  void _setOn(String on) {
    _dirty = true;
    _refused = null;
    setState(() {
      _on = on;
      if (on.isEmpty) _stays = false;
      _recompute();
    });
    _watchComputers();
  }

  bool get _remoteStays => _on.isNotEmpty && _stays;

  String get _stayingName =>
      _path != null ? _leaf(_path!) : '$_compName.${_format.extension}';

  String _computerName(String id) => id == '*'
      ? l10n.remoteThatComputer
      : _computers.where((c) => c.id == id).firstOrNull?.name ?? '';

  static String _lacks(BridgeRemoteFit_Lacks lacks) => l10n.remoteLacks([
        if (lacks.plugins.isNotEmpty) l10n.remotePlugins(lacks.plugins.length),
        if (lacks.fonts.isNotEmpty) l10n.remoteFonts(lacks.fonts.length),
        if (lacks.models.isNotEmpty) l10n.remoteModels(lacks.models.length),
      ].join(', '));

  String? _cannot(String id) {
    final computer = _computers.where((c) => c.id == id).firstOrNull;
    if (computer == null) return null;
    if (!computer.takes) return l10n.remoteNotTaking;
    if (_fits[id] case BridgeRemoteFit_TooOld(:final needs)) {
      return l10n.remoteNeedsVersion(needs);
    }
    return null;
  }

  /// The graphics card a computer exports on, and its memory as the card is
  /// sold by, on hover in the list. Null while it hasn't said.
  String? _card(String id) {
    final computer = _computers.where((c) => c.id == id).firstOrNull;
    if (computer == null || computer.gpu.isEmpty) return null;
    final memory = (computer.gpuMemory / (1 << 30)).round();
    return memory > 0
        ? '${computer.gpu} · $memory ${l10n.unitGb}'
        : computer.gpu;
  }

  String? _standing(String id) {
    final computer = _computers.where((c) => c.id == id).firstOrNull;
    if (computer == null) return null;
    if (_cannot(id) case final why?) return why;
    if (!computer.online) return remoteAwayWords(computer.seen);
    final fit = _fits[id];
    if (fit is BridgeRemoteFit_Checking) return l10n.remoteChecking;
    if (fit is BridgeRemoteFit_Lacks) return _lacks(fit);
    if (computer.exporting) return l10n.remoteExporting;
    if (computer.queued > 0) return l10n.remoteQueued(computer.queued);
    return fit is BridgeRemoteFit_Ready ? l10n.remoteReady : null;
  }

  List<Widget> _remoteRows(LumitTheme t) => [
        _row(t, l10n.remoteExportOn, _computerList()),
        if (_on.isNotEmpty) _landsRow(t),
      ];

  Widget _computerList() => SizedBox(
            height: dialogControlHeight,
            // Read again as the list is reached for, by pointer or by Tab,
            // so it opens on how each computer stands now.
            child: Focus(
              canRequestFocus: false,
              skipTraversal: true,
              onFocusChange: (on) {
                if (on) setState(_readComputers);
              },
              child: Listener(
                onPointerDown: (_) => setState(_readComputers),
                child: BareDropdown<String>(
                  key: const ValueKey('export-on'),
                  value: _on,
                  options: [
                    '',
                    if (_computers.length > 1) '*',
                    for (final c in _computers) c.id,
                  ],
                  label: (id) => switch (id) {
                    '' => l10n.deviceThisComputer,
                    '*' => l10n.remoteAnyComputer,
                    _ => _computerName(id),
                  },
                  aside: _standing,
                  note: _card,
                  disabledReason: _cannot,
                  onChanged: _setOn,
                ),
              ),
            ),
          );

  Widget _landsRow(LumitTheme t) => _row(
        t,
        l10n.remoteFileGoesTo,
        Row(children: [
          _landsChip(t, false, l10n.deviceThisComputer),
          _landsChip(t, true, _computerName(_on)),
        ]),
      );

  void _setStays(bool stays) => _change(() => _stays = stays);

  Widget _landsChip(LumitTheme t, bool stays, String label) {
    final on = _stays == stays;
    return FocusableActionDetector(
      shortcuts: const {
        SingleActivator(LogicalKeyboardKey.enter): ActivateIntent(),
        SingleActivator(LogicalKeyboardKey.space): ActivateIntent(),
      },
      actions: {
        ActivateIntent: CallbackAction<ActivateIntent>(onInvoke: (_) {
          _setStays(stays);
          return null;
        }),
      },
      child: HoverMark(
      builder: (context, lit) => GestureDetector(
        key: ValueKey<String>('export-lands-${stays ? 'there' : 'here'}'),
        behavior: HitTestBehavior.opaque,
        onTap: () => _setStays(stays),
        child: Container(
          margin: const EdgeInsetsDirectional.only(end: dialogTabGap),
          padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 4),
          decoration: BoxDecoration(
            borderRadius: BorderRadius.circular(t.tokens.rMd),
            border: Border.all(
                color: Focus.of(context).hasFocus
                    ? t.m.accentLine
                    : on
                        ? t.hairlineStrong
                        : const Color(0x00000000)),
          ),
          child: Text(
            t.kickerCase(label),
            style: on
                ? t.kickerOn
                : t.kicker.copyWith(
                    color: Color.lerp(t.kicker.color, t.textPrimary, lit)),
          ),
        ),
      ),
      ),
    );
  }

  String? get _remoteSummary {
    if (_on.isEmpty || _on == '*') return null;
    final computer = _computers.where((c) => c.id == _on).firstOrNull;
    if (computer == null || computer.online) return null;
    return l10n.remoteWaitsFor(computer.name);
  }

  Widget? _lacksLine(LumitTheme t) {
    if (_on.isEmpty || _on == '*') return null;
    final fit = _fits[_on];
    if (fit is! BridgeRemoteFit_Lacks) return null;
    return LumitTooltip(
      message: [...fit.plugins, ...fit.fonts, ...fit.models].join(', '),
      child: Text(
        _lacks(fit),
        key: const ValueKey('export-summary'),
        style: t.body.copyWith(color: t.warning),
      ),
    );
  }

  bool _store() {
    final path = _free;
    if (path == null || !_canQueue) return false;
    try {
      exportQueueUpdate(id: widget.queued!, spec: _spec, path: path);
    } catch (_) {
      setState(() => _refused = l10n.exportQueueNotWaiting);
      return false;
    }
    _dirty = false;
    return true;
  }

  Future<void> _saveQueued() async {
    if (_failedItem) {
      final path = _free;
      final id = widget.queued;
      if (path == null || id == null) return;
      try {
        final copy = _ofRun ? exportQueueAgain(id: id) : null;
        if (copy == null) {
          widget.comp.queueExport(spec: _spec, path: path, start: false);
        } else {
          exportQueueUpdate(id: copy, spec: _spec, path: path);
        }
      } catch (error) {
        setState(() => _refused = '$error');
        return;
      }
      exportQueueRemove(id: id);
      _used();
      drop();
      widget.onClose();
    } else if (_store()) {
      _used();
      widget.onClose();
    }
  }

  String _timecode(int frames, double rate) =>
      timecodeOfRate(frames, (rate * 1000).round(), 1000);

  String _clock(int frame) => _timecode(frame + _compStart, _compFps);

  static String _leaf(String path) => path.split(RegExp(r'[/\\]')).last;
}

/// A rate as one number: `60`, `23.976` — trailing zeros dropped, so the
/// ordinary rates read as ordinary numbers.
String exportRate(double rate) {
  final whole = rate.roundToDouble();
  if ((rate - whole).abs() < 0.0005) return '${whole.toInt()}';
  return rate
      .toStringAsFixed(3)
      .replaceFirst(RegExp(r'0+$'), '')
      .replaceFirst(RegExp(r'\.$'), '');
}
