// The Captions panel: a caption layer's captions, a row each, in the order
// they show, to read, retype, retime, split, join, find and restyle.
//
// It shows the selected layer when that is a caption layer, and the top
// caption layer of the composition otherwise; a dropdown picks among several.
// The captions are read when the document moves, never while drawing, and the
// list is lazy, so a two-hour layer scrolls as freely as a short one.
// Which captions are picked is shared with the Timeline's captions row.

import 'word_timing_frb.dart';
import '../shell/dialog_frame.dart' show askLumitChoice;
import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:flutter/gestures.dart' show kDoubleTapSlop;
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:uuid/uuid.dart' show UuidValue;
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/src/rust/api/captions.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/keymap.dart';
import 'package:provider/provider.dart';

import '../icons/icons.dart';
import '../icons/lumit_icons.dart';
import '../l10n/strings.dart';
import '../state/caption_tracks.dart';
import '../state/dock.dart' show Panel;
import '../state/group_clock.dart';
import '../state/timecode.dart';
import '../theme/theme.dart';
import '../widgets/controls.dart';
import '../widgets/layout_selector.dart';
import '../widgets/measured_list.dart';
import 'caption_layers.dart';
import 'captions_rows_frb.dart';
import 'captions_states_frb.dart';
import 'captions_tools_frb.dart';
import 'cut_clipboard.dart';
import 'expressions_panel_frb.dart' show panelBar;
import 'placeholder.dart';
import 'timeline_extras_frb.dart' show DoubleTap;
import 'timeline_layer_menu_frb.dart' show showMenuEntriesAt;
import '../shell/menu_bar_frb.dart' show MenuEntry;

class CaptionsPanelFrb extends StatefulWidget {
  const CaptionsPanelFrb({super.key});

  @override
  State<CaptionsPanelFrb> createState() => _CaptionsPanelFrbState();
}

class _CaptionsPanelFrbState extends State<CaptionsPanelFrb> {
  late final LumitState _app = Provider.of<LumitState>(context, listen: false);
  late final LumitUiState _ui =
      Provider.of<LumitUiState>(context, listen: false);

  List<BridgeLayerEntry> _layers = const [];
  BridgeLayerEntry? _entry;

  UuidValue? _picked;

  BridgeCaptions? _captions;
  int get _frame => _entry == null ? _ui.playheadFrame.value : _ui.frameOn(_entry!.layer);
  List<CaptionRow> _rows = const [];
  UuidValue? _readLayer;
  CaptionTrack? _track;
  final _sources = <UuidValue, _CaptionSource>{};
  final _shown = <_ShownCaption>[];
  final _positions = <(UuidValue, int), int>{};
  bool _all = true;
  bool get _combined => _all && _sources.length > 1;
  int _following = -1;

  void _projectRows() {
    _shown.clear();
    _positions.clear();
    _measured = null;
    for (final source in _sources.values) {
      if (!_all && source.id != _readLayer) continue;
      for (final (index, row) in source.rows.indexed) {
        _shown.add((source: source, index: index, row: row));
      }
    }
    if (_combined) {
      _shown.sort((a, b) {
        final c = a.row.shown.from.compareTo(b.row.shown.from);
        return c == 0 ? a.source.order.compareTo(b.source.order) : c;
      });
    }
    for (final (index, entry) in _shown.indexed) {
      _positions[(entry.source.id, entry.index)] = index;
    }
    _following = -1;
  }

  bool _focusRow(_ShownCaption item) {
    final id = item.source.id;
    if (_sources[id] != item.source) return false;
    if (_readLayer != id) {
      _picked = id;
      _ui.setSelection([item.source.entry.layer]);
      _sync();
    }
    return _readLayer == id && _rows.elementAtOrNull(item.index) == item.row;
  }

  bool _canCreate = false;

  int _current = -1;
  final _canSplit = ValueNotifier(false);

  int? _anchor;

  final _scroll = ReadingScrollController();
  DateTime _scrolledByHand = DateTime.fromMillisecondsSinceEpoch(0);

  final TextEditingController _find = TextEditingController();
  final FocusNode _findFocus = FocusNode();
  final TextEditingController _with = TextEditingController();
  bool _replacing = false;
  bool _matchCase = false;
  bool _wholeWord = false;

  List<(int, int)> _found = const [];
  Set<int>? _findScope;
  int _foundAt = -1;
  String _foundText = '';

  int? _typing;
  String _typed = '';
  String _typedWords = '';
  final TextEditingController _typeText = TextEditingController();
  final FocusNode _typeFocus = FocusNode();

  (int, bool)? _timing;
  final TextEditingController _timeText = TextEditingController();

  bool Function()? _priorCopy;
  bool Function()? _priorCut;
  bool Function()? _priorDelete;

  @override
  void initState() {
    super.initState();
    _ui.captionTracks.addListener(_sync);
    _ui.model.addListener(_sync);
    _ui.selectedLayer.addListener(_selectionChanged);
    _ui.playheadFrame.addListener(_playheadMoved);
    _ui.captionSelection.addListener(_redraw);
    _ui.panelSearchRequest.addListener(_searchAsked);
    _ui.selectAllRequest.addListener(_selectAllAsked);
    _find.addListener(_findChanged);
    _priorCopy = _ui.copyClaim;
    _priorCut = _ui.cutClaim;
    _ui.copyClaim = _copyClaim;
    _ui.cutClaim = _cutClaim;
    _priorDelete = _ui.deleteClaim;
    _ui.deleteClaim = _deleteClaim;
    HardwareKeyboard.instance.addHandler(_onKey);
    _sync();
  }

  @override
  void dispose() {
    _ui.captionTracks.removeListener(_sync);
    for (final source in _sources.values) {
      source.cursor.dispose();
    }
    HardwareKeyboard.instance.removeHandler(_onKey);
    if (_ui.copyClaim == _copyClaim) _ui.copyClaim = _priorCopy;
    if (_ui.cutClaim == _cutClaim) _ui.cutClaim = _priorCut;
    if (_ui.deleteClaim == _deleteClaim) _ui.deleteClaim = _priorDelete;
    _ui.model.removeListener(_sync);
    _ui.selectedLayer.removeListener(_selectionChanged);
    _ui.playheadFrame.removeListener(_playheadMoved);
    _ui.captionSelection.removeListener(_redraw);
    _ui.panelSearchRequest.removeListener(_searchAsked);
    _ui.selectAllRequest.removeListener(_selectAllAsked);
    _commitTyping(closing: true);
    _canSplit.dispose();
    _scroll.dispose();
    _find.dispose();
    _findFocus.dispose();
    _with.dispose();
    _typeText.dispose();
    _typeFocus.dispose();
    _timeText.dispose();
    super.dispose();
  }

  void _redraw() {
    if (mounted && _replacing && _findScope == null) setState(() {});
  }

  void _selectionChanged() {
    if (_layers.length > 1 &&
        shownCaptionLayer(_ui, _layers, picked: _picked)?.layer != _entry?.layer) {
      _sync();
    }
  }

  (int, int) get _fps => _ui.model.fpsExact;

  void _sync() {
    if (!mounted) return;
    final comp = _ui.selectedComp;
    final tracks = _ui.captionTracks;
    final layers = [
      if (comp != null)
        for (final entry in _ui.model.heldLayers)
          if (tracks.has(entry.layer.internallayerId.toString())) entry,
    ];
    final stale = _sources.keys.toSet();
    var changed = false;
    for (final (i, layer) in layers.indexed) {
      final key = layer.layer.internallayerId;
      final data = tracks.track(key.toString());
      if (data == null) continue;
      stale.remove(key);
      final current = _sources[key];
      if (current != null &&
          identical(data, current.track) &&
          current.fps == _fps &&
          current.clock == clockOf(layer.layer)) {
        changed |= current.order != i ||
            current.entry.info.name != layer.info.name ||
            current.entry.info.switches.locked != layer.info.switches.locked;
        current.entry = layer;
        current.order = i;
      } else {
        changed = true;
        current?.cursor.dispose();
        _sources[key] = _CaptionSource(layer, i, data, _fps);
      }
    }
    for (final key in stale) {
      _sources.remove(key)?.cursor.dispose();
      changed = true;
    }
    final entry = shownCaptionLayer(_ui, layers, picked: _picked);
    final id = entry?.layer.internallayerId;
    final track = id == null ? null : tracks.track(id.toString());
    final canCreate = comp != null;
    final other = id != _readLayer;
    final moved = other || !identical(track, _track) ||
        (track != null && !identical(_rows, _sources[id]?.rows));
    if (moved) {
      if (other) {
        _commitTyping();
        _typing = null;
        _timing = null;
        _anchor = null;
      }
      final held = _track;
      final anchor = other || _anchor == null
          ? null
          : _rows.elementAtOrNull(_anchor!)?.index;
      _entry = entry;
      _readLayer = id;
      _findScope = null;
      _foundAt = -1;
      _read(track);
      if (!other && held != null && track != null) {
        _follow(held, track, anchor);
      }
    }
    if (changed || other) {
      _projectRows();
      _updateCursor();
    }
    if (!changed &&
        !moved &&
        canCreate == _canCreate &&
        entry?.info.switches.locked == _entry?.info.switches.locked &&
        listEquals(_ids(layers), _ids(_layers))) {
      return;
    }
    setState(() {
      _layers = layers;
      _entry = entry;
      _canCreate = canCreate;
    });
  }

  List<UuidValue> _ids(List<BridgeLayerEntry> layers) =>
      [for (final e in layers) e.layer.internallayerId];

  void _read(CaptionTrack? track) {
    _measured = null;
    _track = track;
    _captions = track?.captions;
    _rows = _sources[_readLayer]?.rows ?? const [];
    _refind();
  }

  void _follow(CaptionTrack held, CaptionTrack now, int? anchor) {
    int row(int? cue) {
      final at = cue == null ? null : now.follow(held, cue);
      return at == null ? -1 : _rowOf(at);
    }

    final from = row(anchor);
    _anchor = from < 0 ? null : from;
    if (_timing case (final cue, final end)?) {
      final at = row(cue);
      _timing = at < 0 ? null : (_rows[at].index, end);
    }
    if (_typing == null) return;
    final untouched = _typeText.text.trim() == _typed.trim();
    final at = row(_typing);
    if (at < 0) {
      _typing = null;
      if (!untouched) {
        _app.postNotice(l10n.speechWordsChanged, error: true);
      }
      return;
    }
    _typing = _rows[at].index;
    if (untouched && _typedWords != wordsOf(_rows[at].cue)) _fillTyping(at);
  }

  void _fillTyping(int row) {
    _typed = _rows[row].text;
    _typedWords = wordsOf(_rows[row].cue);
    _typeText.value = TextEditingValue(
        text: _typed,
        selection: TextSelection(baseOffset: 0, extentOffset: _typed.length));
  }

  int _rowOf(int cue) {
    final at = _track?.placeOf(cue);
    if (at == null) return -1;
    return _sources[_readLayer]
            ?.rowAt(at, _ui.playheadFrame.value.toDouble()) ??
        -1;
  }

  void _updateCursor() {
    final frame = _ui.playheadFrame.value.toDouble();
    var follow = -1;
    _current = -1;
    for (final source in _sources.values) {
      final track = source.track;
      final own = source.clock?.ownAt(frame) ?? frame;
      final at = track.at(own);
      final i = track.speechAt(own);
      final hit = i == null ? null : track.speech[i];
      source.cursor.value = (
        cue: at == null ? null : track.cues[at].index,
        spoken: hit == null ? null : track.cues[hit.at].index,
        word: hit?.word,
      );
      if (at != null) {
        final row = source.rowAt(at, frame);
        if (source.id == _readLayer) _current = row;
        final place = _positions[(source.id, row)] ?? -1;
        if (place > follow) follow = place;
      }
    }
    _canSplit.value = _current >= 0;
    _following = follow;
  }

  void _playheadMoved() {
    if (!mounted) return;
    final previous = _following;
    _updateCursor();
    if (previous == _following) return;
    final byHand =
        DateTime.now().difference(_scrolledByHand) < const Duration(seconds: 4);
    if (_following >= 0 && _ui.playing.value && !byHand) {
      _revealPlace(_following, ease: true);
    }
  }

  MeasuredHeights? _measured;
  MeasuredHeights get _places => _measured ??= MeasuredHeights(
      _shown.length,
      (_) => (_combined ? 18 : 0) + _heights.estimate(wide: _wide),
      _measure);

  double _measure(int i) {
    final item = _shown[i];
    final active = item.source.id == _readLayer;
    return (_combined ? 18 : 0) +
        _heights.of(item.row,
            wide: _wide,
            typing: active && item.row.index == _typing,
            timing: active && item.row.index == _timing?.$1);
  }

  bool _wide = false;
  final CaptionRowHeights _heights = CaptionRowHeights();
  (int?, int?)? _editingHeights;

  void _reveal(int row, {bool ease = false}) {
    final at = _readLayer;
    if (at != null) _revealPlace(_positions[(at, row)] ?? -1, ease: ease);
  }

  void _revealPlace(int row, {bool ease = false}) {
    if (!_scroll.hasClients || row < 0 || row >= _shown.length) return;
    final top = _places.targetTop(row);
    _scroll.reveal(top, top + _measure(row),
        motion: ease ? ThemeScope.of(context).motion.reveal : null);
  }

  Set<int> get _picks {
    final selection = _ui.captionSelection;
    return selection.layer == _readLayer ? selection.cues : const {};
  }

  void _choose(Set<int> cues) => _ui.captionSelection.choose(_readLayer, cues);

  final _taps = DoubleTap();
  (UuidValue?, int, int?, bool?)? _target;

  void _press(int row, Offset at, int? word, bool? end) {
    final keys = HardwareKeyboard.instance;
    final cue = _rows[row].index;
    final target = (_readLayer, cue, word, end);
    final twice = _taps.tap(at: at, slop: kDoubleTapSlop) && _target == target;
    _target = target;
    if (twice) {
      if (end == null) {
        _type(cue);
      } else {
        _time(cue, end);
      }
      return;
    }
    if (keys.isShiftPressed && _anchor != null) {
      final from = _anchor!.clamp(0, _rows.length - 1);
      final (a, b) = from <= row ? (from, row) : (row, from);
      _choose({for (var i = a; i <= b; i++) _rows[i].index});
    } else if (keys.isControlPressed || keys.isMetaPressed) {
      final picks = {..._picks};
      if (!picks.remove(cue)) picks.add(cue);
      _choose(picks);
      _anchor = row;
    } else {
      _choose({cue});
      _anchor = row;
    }
    final shown = _rows[row].shown;
    final hit = word == null ? null : _rows[row].cue.words[word];
    final spans = captionRangeSpans(
        hit?.start, hit?.end, _fps, _sources[_readLayer]?.clock);
    final spoken = spans
        .where((s) => s.from < shown.to && s.to > shown.from)
        .firstOrNull;
    _ui.scrubTo(spoken?.from ?? spans.firstOrNull?.from ?? shown.from);
  }

  bool _step(int by) {
    if (_rows.isEmpty) return false;
    final picked = _picks;
    final anchor = HardwareKeyboard.instance.isShiftPressed
        ? _anchor?.clamp(0, _rows.length - 1)
        : null;
    final first = _rows.indexWhere((r) => picked.contains(r.index));
    final last = _rows.lastIndexWhere((r) => picked.contains(r.index));
    final at = (anchor == null ? by > 0 : first == anchor) ? last : first;
    final next = at < 0
        ? (_current >= 0 ? _current : 0)
        : (at + by).clamp(0, _rows.length - 1);
    if (anchor != null) {
      final (a, b) = anchor <= next ? (anchor, next) : (next, anchor);
      _choose({for (var i = a; i <= b; i++) _rows[i].index});
    } else {
      _choose({_rows[next].index});
      _anchor = next;
    }
    _ui.scrubTo(_rows[next].shown.from);
    _reveal(next);
    return true;
  }

  void _selectAllAsked() {
    if (!mounted || !_ui.selectAllRequestIsFor(Panel.captions)) return;
    _choose({for (final row in _rows) row.index});
  }

  void _edited() {
    final entry = _entry;
    if (entry != null) _ui.captionTracks.reread(entry.layer);
    _app.notifyDocumentChanged();
    _ui.model.refresh();
  }

  bool _try(void Function() edit, {String? refused}) {
    try {
      edit();
      _edited();
      return true;
    } catch (_) {
      _app.postNotice(refused ?? l10n.captionsEditFailed, error: true);
      return false;
    }
  }

  void _type(int cue) {
    _commitTyping();
    final row = _rowOf(cue);
    if (row < 0) return;
    setState(() {
      _timing = null;
      _typing = cue;
      _fillTyping(row);
    });
    _choose({cue});
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (!mounted) return;
      _reveal(_rowOf(cue));
      _typeFocus.requestFocus();
    });
  }

  void _commitTyping({bool closing = false}) {
    final cue = _typing;
    final layer = _entry?.layer;
    final held = _track;
    if (cue == null) return;
    _typing = null;
    final text = _typeText.text.trim(), was = _typedWords;
    if (!closing) setState(() {});
    if (layer == null || held == null || text == _typed.trim()) return;
    void save() {
      final tracks = _ui.captionTracks..reread(layer);
      final now = tracks.track(layer.internallayerId.toString());
      final at = now?.follow(held, cue);
      if (at == null || wordsOf(now!.captions.cues[at]) != was) {
        _app.postNotice(l10n.speechWordsChanged, error: true);
        return;
      }
      _try(() => layer.changeCues(changes: [
            BridgeCueChange(index: at, original: was, replacement: text)
          ]));
    }

    // The save redraws panels, which nothing may while this one is taken down.
    closing ? scheduleMicrotask(save) : save();
  }

  void _cancelTyping() => setState(() => _typing = null);

  void _time(int cue, bool end) {
    _commitTyping();
    final row = _rowOf(cue);
    if (row < 0) return;
    final shown = _rows[row].shown;
    final frame = end ? shown.to : shown.from;
    final (n, d) = _fps;
    final text = timecodeOfRate(frame + _ui.model.startFrame, n, d);
    setState(() {
      _timing = (cue, end);
      _timeText.value = TextEditingValue(
          text: text,
          selection: TextSelection(baseOffset: 0, extentOffset: text.length));
    });
    _choose({cue});
  }

  void _commitTime() {
    final timing = _timing;
    final comp = _ui.selectedComp;
    final layer = _entry?.layer;
    if (timing == null || comp == null || layer == null) return;
    setState(() => _timing = null);
    final (cue, end) = timing;
    final row = _rowOf(cue);
    if (row < 0) return;
    final (n, d) = _fps;
    final typed = framesOfTimecode(_timeText.text, n, d);
    if (typed == null) return;
    final frame = typed - _ui.model.startFrame;
    final was = _rows[row];
    final (:from, :to, :backwards) = was.shown;
    if (frame == (end ? to : from)) return;
    final at = _ui.timeOn(layer, comp, backwards ? frame - 1 : frame);
    final last = end != backwards;
    _try(() => layer.setCueSpan(
        cue: cue,
        start: last ? was.cue.start! : at,
        end: last ? at : was.cue.end!));
  }

  void _split() {
    final comp = _ui.selectedComp;
    final layer = _entry?.layer;
    if (comp == null || layer == null) return;
    if (_try(() => layer.splitCueAt(at: _ui.timeOn(layer, comp)),
        refused: l10n.captionsNothingToSplit)) {
      final at = _current;
      if (at >= 0) _choose({_rows[at].index});
    }
  }

  bool _allShown(int first, int count) {
    final at = _rowOf(first);
    return at >= 0 &&
        at + count <= _rows.length &&
        Iterable.generate(count, (i) => _rows[at + i].index == first + i)
            .every((next) => next);
  }

  void _join() {
    final layer = _entry?.layer;
    if (layer == null) return;
    final picks = _picks.toList()..sort();
    if (picks.isEmpty && _current >= 0) picks.add(_rows[_current].index);
    if (picks.isEmpty) return;
    final first = picks.first;
    final count = picks.length == 1 ? 2 : picks.last - first + 1;
    if (!_allShown(first, count)) {
      _app.postNotice(l10n.captionsNothingToJoin, error: true);
      return;
    }
    if (_try(() => layer.mergeCues(first: first, count: count),
        refused: l10n.captionsNothingToJoin)) {
      _choose({first});
    }
  }

  void _add() {
    final comp = _ui.selectedComp;
    final layer = _entry?.layer;
    if (comp == null || layer == null) return;
    int? made;
    if (_try(
        () => made = layer.addCue(
            at: _ui.timeOn(layer, comp), text: ''),
        refused: l10n.captionsCannotAddHere)) {
      final cue = made;
      if (cue != null) {
        WidgetsBinding.instance.addPostFrameCallback((_) => _type(cue));
      }
    }
  }

  void _remove(Iterable<int> cues) {
    final layer = _entry?.layer;
    if (layer == null || cues.isEmpty) return;
    if (_try(() => layer.removeCues(cues: cues.toList()))) _choose({});
  }

  bool _copyClaim() => _copyPicked(cut: false);

  bool _cutClaim() => _copyPicked(cut: true);

  bool _copyPicked({required bool cut}) {
    if (!mounted || _ui.activePanel != Panel.captions) {
      return (cut ? _priorCut : _priorCopy)?.call() ?? false;
    }
    final comp = _ui.selectedComp;
    final track = _track;
    final cues = _picks;
    if (comp == null || track == null || cues.isEmpty) return false;
    final clips = [
      for (final cue in cues)
        if (track.placeOf(cue) case final at?)
          if (track.cues[at].clip case final id?) id,
    ];
    if (clips.length == cues.length &&
        copyTimelineClips(_app, _ui, comp, clips, linked: false) &&
        cut) {
      _remove(cues);
    }
    return true;
  }

  bool _deleteClaim() {
    if (!mounted || _ui.activePanel != Panel.captions) {
      return _priorDelete?.call() ?? false;
    }
    if (_entry case final entry?) _ui.captionTracks.reread(entry.layer);
    if (_picks.isEmpty) return false;
    _remove(_picks);
    return true;
  }

  void _searchAsked() {
    if (mounted && _ui.searchRequestIsFor(Panel.captions)) {
      _findFocus.requestFocus();
    }
  }

  void _findChanged() {
    if (_find.text == _foundText) return;
    _foundText = _find.text;
    _foundAt = -1;
    setState(_refind);
  }

  void _refind() {
    final find = _find.text;
    _found = find.isEmpty
        ? const []
        : [
            for (var i = 0; i < _rows.length; i++)
              if (_findScope == null || _findScope!.contains(_rows[i].index))
                for (final offset in captionMatches(_rows[i].text, find,
                    matchCase: _matchCase, wholeWord: _wholeWord))
                  (i, offset),
          ];
    if (_foundAt >= _found.length) _foundAt = _found.length - 1;
  }

  void _stepFound(int by) {
    if (_found.isEmpty) return;
    if (_foundAt < 0) {
      final now = _frame;
      _foundAt = by > 0
          ? _found.indexWhere((r) => _rows[r.$1].start >= now)
          : _found.lastIndexWhere((r) => _rows[r.$1].start < now);
      if (_foundAt < 0) _foundAt = by > 0 ? 0 : _found.length - 1;
    } else {
      _foundAt = (_foundAt + by) % _found.length;
    }
    final row = _found[_foundAt].$1;
    setState(() {});
    _choose({_rows[row].index});
    _anchor = row;
    _ui.scrubTo(_rows[row].shown.from);
    _reveal(row);
  }

  void _replaceOne() => _applyMatches(false);
  void _replaceAll() => _applyMatches(true);

  Future<void> _applyMatches(bool all) async {
    final layer = _entry?.layer;
    if (layer == null || _found.isEmpty || _find.text.isEmpty) return;
    if (!all && _foundAt < 0) _stepFound(1);
    final matches = all ? _found : [_found[_foundAt]];
    final byRow = <int, String>{};
    for (final (i, offset) in matches.reversed) {
      byRow[i] = (byRow[i] ?? _rows[i].text)
          .replaceRange(offset, offset + _find.text.length, _with.text);
    }
    final changes = [
      for (final entry in byRow.entries)
        BridgeCueChange(
            index: _rows[entry.key].index,
            original:
                _rows[entry.key].cue.original ?? _rows[entry.key].cue.text,
            replacement: entry.value)
    ];
    if (all) {
      final accepted = await askLumitChoice<bool>(
          context: context,
          title: l10n.transcriptReplaceAll,
          question: l10n.speechBatchCaptions(matches.length, changes.length),
          answers: [(l10n.captionsReplace, true)]);
      if (accepted != true || !mounted || layer != _entry?.layer) return;
    }
    if (_try(() => layer.changeCues(changes: changes))) {
      if (all) {
        _app.postNotice(l10n.captionsReplaced(matches.length));
      } else {
        final (row, offset) = matches.single;
        final past = offset + _with.text.length;
        final next = _found.indexWhere(
            (hit) => hit.$1 > row || (hit.$1 == row && hit.$2 >= past));
        _foundAt = next < 0 ? 0 : next;
        _stepFound(0);
      }
    }
  }

  bool _onKey(KeyEvent event) {
    if (event is! KeyDownEvent && event is! KeyRepeatEvent) return false;
    if (!mounted || lumitModalOpen || _ui.activePanel != Panel.captions) {
      return false;
    }
    final focused = FocusManager.instance.primaryFocus?.context;
    if (focused != null &&
        (focused.widget is EditableText ||
            focused.findAncestorWidgetOfExactType<EditableText>() != null)) {
      return false;
    }
    if (_entry == null) return false;
    switch (_ui.keymap.actionFor(BridgeKeyContext.captions, event)) {
      case 'captions.split':
        _split();
        return true;
      case 'captions.merge':
        _join();
        return true;
      case 'captions.add':
        _add();
        return true;
    }
    final keys = HardwareKeyboard.instance;
    if (keys.isControlPressed || keys.isMetaPressed || keys.isAltPressed) {
      return false;
    }
    switch (event.logicalKey) {
      case LogicalKeyboardKey.arrowUp:
        return _step(-1);
      case LogicalKeyboardKey.arrowDown:
        return _step(1);
      case LogicalKeyboardKey.enter || LogicalKeyboardKey.numpadEnter:
        if (_ui.keymap.stops(event)) return false;
        if (event is KeyRepeatEvent) return true;
        final picks = _picks.toList()..sort();
        final cue =
            picks.firstOrNull ?? (_current >= 0 ? _rows[_current].index : null);
        if (cue == null) return false;
        _type(cue);
        return true;
    }
    return false;
  }

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    final comp = _ui.selectedComp;
    if (comp == null) {
      return PlaceholderPanel(
        icon: LumitIcon.text,
        title: l10n.panelCaptions,
        hint: l10n.selectACompositionFirst,
      );
    }
    final speech = _app.transcription;
    final entry = _entry;
    final captions = _captions;
    if (entry == null || captions == null) {
      return ListenableBuilder(
        listenable: speech,
        builder: (context, _) {
          final event = speech.progress.value;
          return event == null
              ? captionsEmpty(context, _ui, canCreate: _canCreate)
              : captionsRunning(_app, event);
        },
      );
    }
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        _bar(t, comp, entry, captions),
        if (_replacing && (_findScope != null || _picks.isNotEmpty))
          Align(
              alignment: Alignment.centerLeft,
              child: HouseCheckbox(
                label: l10n.speechScope,
                value: _findScope != null,
                onChanged: (on) => setState(() {
                  _findScope = on ? _picks.toSet() : null;
                  _foundAt = -1;
                  _refind();
                }),
              )),
        if (_replacing)
          captionsReplaceBar(
            t,
            replaceWith: _with,
            enabled: _find.text.isNotEmpty && _found.isNotEmpty,
            onReplace: _replaceOne,
            onReplaceAll: _replaceAll,
            matchCase: _matchCase,
            wholeWord: _wholeWord,
            onMatchCase: () => setState(() {
              _matchCase = !_matchCase;
              _refind();
            }),
            onWholeWord: () => setState(() {
              _wholeWord = !_wholeWord;
              _refind();
            }),
          ),
        ListenableBuilder(
          listenable: speech,
          builder: (context, _) {
            final event = speech.progress.value;
            return event == null
                ? const SizedBox.shrink()
                : captionsStrip(t, _app, event);
          },
        ),
        Expanded(child: _list(t)),
      ],
    );
  }

  Widget _bar(LumitTheme t, CompositionReference comp, BridgeLayerEntry entry,
      BridgeCaptions captions) {
    final layer = entry.layer;
    final hasRows = _rows.isNotEmpty;
    const gap = SizedBox(width: 6);
    final count = _find.text.isEmpty
        ? null
        : _found.isEmpty
            ? l10n.captionsFoundNone
            : _foundAt < 0
                ? '${_found.length}'
                : l10n.captionsFoundOf(_foundAt + 1, _found.length);
    return Container(
      height: 26,
      color: t.surface1,
      padding: const EdgeInsets.symmetric(horizontal: 6),
      child: panelBar(
        least: _layers.length > 1 ? 400 : 300,
        child: Row(
          children: [
            if (_layers.length > 1) ...[
              SizedBox(
                width: 108,
                height: 20,
                child: BareDropdown<int>(
                  key: const ValueKey('captions-layer'),
                  dense: true,
                  value: _all ? -1 : _layers.indexOf(entry),
                  options: [-1, for (var i = 0; i < _layers.length; i++) i],
                  label: (i) =>
                      i < 0 ? l10n.captionsAllSpeakers : _layers[i].info.name,
                  onChanged: (i) {
                    setState(() {
                      _all = i < 0;
                      _projectRows();
                      _updateCursor();
                    });
                    if (_all) return;
                    final id = _layers[i].layer.internallayerId;
                    _picked = id;
                    final picked = _layers
                        .firstWhere((e) => e.layer.internallayerId == id);
                    _ui.setSelection([picked.layer]);
                    _sync();
                  },
                ),
              ),
              gap,
            ],
            Expanded(
              child: Focus(
                canRequestFocus: false,
                skipTraversal: true,
                onKeyEvent: (_, event) {
                  if (event is! KeyDownEvent ||
                      event.logicalKey != LogicalKeyboardKey.enter &&
                          event.logicalKey != LogicalKeyboardKey.numpadEnter) {
                    return KeyEventResult.ignored;
                  }
                  _stepFound(HardwareKeyboard.instance.isShiftPressed ? -1 : 1);
                  return KeyEventResult.handled;
                },
                child: HouseTextField(
                  key: const ValueKey('captions-find'),
                  controller: _find,
                  focusNode: _findFocus,
                  hint: l10n.captionsFind,
                  width: double.infinity,
                  onCancelled: () => _find.clear(),
                ),
              ),
            ),
            if (count != null) ...[
              gap,
              Text(count,
                  key: const ValueKey('captions-found'),
                  style: captionTimeStyle(t)),
              captionsMark(
                  t,
                  'captions-found-prev',
                  l10n.captionsFoundPrevious,
                  LumitIcons.previousKey,
                  _found.isEmpty ? null : (_) => _stepFound(-1)),
              captionsMark(
                  t,
                  'captions-found-next',
                  l10n.captionsFoundNext,
                  LumitIcons.nextKey,
                  _found.isEmpty ? null : (_) => _stepFound(1)),
            ],
            captionsMark(
                t,
                'captions-replace-toggle',
                l10n.captionsReplace,
                glyphFor(LumitIcons.replace, on: _replacing),
                (_) => setState(() => _replacing = !_replacing),
                active: _replacing),
            gap,
            captionsMark(t, 'captions-add', l10n.captionsAdd,
                LumitIcons.addToQueue, (_) => _add(),
                action: 'captions.add'),
            ValueListenableBuilder<bool>(
              valueListenable: _canSplit,
              builder: (_, enabled, child) => captionsMark(
                  t,
                  'captions-split',
                  l10n.captionsSplit,
                  LumitIcons.razor,
                  enabled ? (_) => _split() : null,
                  action: 'captions.split'),
            ),
            captionsMark(t, 'captions-join', l10n.captionsJoin, LumitIcons.heal,
                hasRows ? (_) => _join() : null,
                action: 'captions.merge'),
            gap,
            captionsMark(
                t,
                'captions-style',
                l10n.captionsStyle,
                LumitIcons.paint,
                (context) => unawaited(showCaptionStylePopover(context,
                    app: _app,
                    ui: _ui,
                    comp: comp,
                    layer: layer,
                    onEdited: _edited))),
            captionsMark(
                t,
                'captions-limits',
                l10n.captionsLimits,
                LumitIcons.switches,
                (context) => unawaited(showCaptionLimitsPopover(context,
                    app: _app,
                    layer: layer,
                    limits: captions.limits,
                    onEdited: _edited))),
            captionsMark(
                t,
                'captions-export',
                l10n.menuExport,
                LumitIcons.export,
                hasRows
                    ? (context) => unawaited(showMenuEntriesAt(
                        context,
                        popupBelow(context),
                        captionExportRows(_app, layer, entry.info.name),
                        width: 180))
                    : null),
            captionsMark(
                t,
                'captions-more',
                l10n.captionsMore,
                LumitIcons.more,
                (context) => unawaited(showMenuEntriesAt(
                    context,
                    popupBelow(context),
                    captionMoreRows(context, _app, layer, captions, _edited),
                    width: 220))),
          ],
        ),
      ),
    );
  }

  Widget _list(LumitTheme t) {
    final (n, d) = _fps;
    final startFrame = _ui.model.startFrame;
    final style = captionTimeStyle(t);
    final painter = TextPainter(
      text: TextSpan(text: timecodeOfRate(0, n, d), style: style),
      textDirection: TextDirection.ltr,
      maxLines: 1,
    )..layout();
    final timeWidth = painter.width.ceilToDouble() + 1;
    painter.dispose();
    final find = _find.text;
    IndexedWidgetBuilder rows(bool wide) => (context, place) {
        final item = _shown[place];
        final source = item.source;
        final row = item.row;
        final i = item.index;
        final active = source.id == _readLayer;
        final editable = !source.entry.info.switches.locked;
        final typing = active && row.index == _typing;
        final timing = active && _timing?.$1 == row.index ? _timing : null;
        final view = SelectionBuilder(
          key: ValueKey((source.id, row.index)),
          selection: _ui.captionSelection,
          selected: () => active && _picks.contains(row.index),
          builder: (selected) => CaptionRowView(
            row: row,
            fps: (n, d),
            startFrame: startFrame,
            wide: wide,
            timeWidth: timeWidth,
            selected: selected,
            cursor: source.cursor,
            readingSpeed: source.track.captions.limits.readingSpeed,
            find: find,
            activeHit: active && _foundAt >= 0 && _found[_foundAt].$1 == i
                ? _found[_foundAt].$2
                : null,
            matchCase: _matchCase,
            wholeWord: _wholeWord,
            typing: typing
                ? CaptionTypingField(
                    controller: _typeText,
                    focusNode: _typeFocus,
                    onCommit: _commitTyping,
                    onCancel: _cancelTyping,
                  )
                : null,
            timing: timing == null
                ? null
                : HouseTextField(
                    key: const ValueKey('caption-timing'),
                    controller: _timeText,
                    autofocus: true,
                    style: captionTimeStyle(t),
                    padding: const EdgeInsets.symmetric(horizontal: 3),
                    width: double.infinity,
                    onSubmitted: (_) => _commitTime(),
                    onTapOutside: _commitTime,
                    onCancelled: () => setState(() => _timing = null),
                  ),
            timingEnd: timing?.$2 ?? false,
            onPress: (at, word, end) {
              if (_focusRow(item)) _press(i, at, word, end);
            },
            onMenu: (at, word) {
              if (_focusRow(item)) _rowMenu(row, at, word);
            },
            onPrevious: editable &&
                    i > 0 &&
                    source.rows[i - 1].cue.canGroupNext &&
                    source.rows[i - 1].index == row.index - 1
                ? () {
                    if (_focusRow(item)) _moveWord(row, true);
                  }
                : null,
            onNext: editable &&
                    row.cue.canGroupNext &&
                    i + 1 < source.rows.length &&
                    source.rows[i + 1].index == row.index + 1
                ? () {
                    if (_focusRow(item)) _moveWord(row, false);
                  }
                : null,
            onSplit: !editable
                ? null
                : (word) {
                    if (!_focusRow(item)) return;
                    final layer = _entry?.layer;
                    if (layer != null &&
                        _try(() =>
                            layer.splitCue(cue: row.index, atWord: word))) {
                      _choose({row.index + 1});
                    }
                  },
          ),
        );
        if (!_combined) return view;
        return Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              SizedBox(
                  height: 18,
                  child: Row(children: [
                    const SizedBox(width: 8),
                    Container(
                        height: 6,
                        width: 6,
                        decoration: BoxDecoration(
                            shape: BoxShape.circle,
                            color: t.labelColour(source.order + 1))),
                    const SizedBox(width: 6),
                    Expanded(
                        child: Text(source.entry.info.name,
                            style: t.small,
                            maxLines: 1,
                            overflow: TextOverflow.ellipsis)),
                  ])),
              Expanded(child: view)
            ]);
        };

    final compactRows = rows(false);
    final wideRows = rows(true);
    return LayoutSelector<double>(
      select: (box) => box.maxWidth,
      builder: (context, width) {
      final wide = width >= timeWidth * 2 + 320;
      final words = width -
          (wide ? (timeWidth + 8) * 2 + 6 : timeWidth + 8) -
          (2 + 6 + 2 + 8 + 22 + 8 + captionArrowWidth);
      final editing = (_typing, _timing?.$1);
      if (_heights.lay(
              words, captionWordStyle(t), MediaQuery.textScalerOf(context)) ||
          _editingHeights != editing ||
          _wide != wide) {
        _wide = wide;
        _measured = null;
        _editingHeights = editing;
      }
      return NotificationListener<ScrollNotification>(
        onNotification: (note) {
          if (note is UserScrollNotification && !_scroll.following) {
            _scrolledByHand = DateTime.now();
          }
          return false;
        },
        child: MeasuredList(
          key: const ValueKey('captions-list'),
          controller: _scroll,
          rows: _places,
          itemBuilder: wide ? wideRows : compactRows,
        ),
      );
    });
  }

  void _moveWord(CaptionRow row, bool previous) {
    final layer = _entry?.layer;
    if (layer == null) return;
    var destination = row.index;
    if (_try(() {
      destination = layer.moveCaptionWord(cue: row.index, previous: previous);
    })) {
      _choose({destination});
    }
  }

  void _rowMenu(CaptionRow row, Offset at, int? word) {
    final layer = _entry?.layer;
    if (layer == null) return;
    if (!_picks.contains(row.index)) {
      _choose({row.index});
      _anchor = _rowOf(row.index);
    }
    final held = _track;
    int? now(int cue) => held == null ? null : _track?.follow(held, cue);
    void on(void Function(int cue) edit) {
      final cue = held == null ? null : _track?.unchanged(held, row.index);
      cue == null
          ? _app.postNotice(l10n.speechWordsChanged, error: true)
          : edit(cue);
    }

    final frame = _frame;
    final inside = frame > row.start && frame < row.end;
    final raised = row.cue.offsetX != 0 || row.cue.offsetY != 0;
    final emphasised = word != null && row.cue.words[word].emphasis;
    final cues = [
      row.cue,
      for (final r in _rows)
        if (r.index != row.index && _picks.contains(r.index)) r.cue,
    ];
    unawaited(showMenuEntriesAt(context, at, [
      MenuEntry(l10n.captionsRetype, () => on(_type)),
      if (word != null && row.cue.words.isNotEmpty)
        MenuEntry(
            row.cue.words[word].needsReview
                ? l10n.speechNeedsTiming
                : l10n.speechWordTiming, () async {
          final at = _rowOf(row.index);
          if (at < 0) return;
          try {
            final apply = await captionWordTiming(context, layer, row.cue, word,
                before: at > 0 ? _rows[at - 1].cue.words.lastOrNull?.end : null,
                after: at + 1 < _rows.length
                    ? _rows[at + 1].cue.words.firstOrNull?.start
                    : null);
            if (!mounted || apply == null) return;
            on((cue) => _try(() => apply(cue)));
          } catch (_) {
            if (mounted) _app.postNotice(l10n.speechWordsChanged, error: true);
          }
        }),
      if (word != null)
        MenuEntry(
            emphasised ? l10n.captionsStopEmphasising : l10n.captionsEmphasise,
            () => on((cue) => _try(() => layer.setWordEmphasis(
                cue: cue, word: word, on_: !emphasised)))),
      MenuEntry(l10n.captionsSplit, inside ? _split : null,
          action: 'captions.split'),
      MenuEntry(
          l10n.captionsJoinNext,
          !_allShown(row.index,2) || !row.cue.canGroupNext
              ? null
              : () => on((cue) => _try(
                  () => layer.mergeCues(first: cue, count: 2),
                  refused: l10n.captionsNothingToJoin))),
      MenuEntry(
          raised ? l10n.captionsPutDown : l10n.captionsRaise,
          () => on((_) => _try(() => layer.raiseCues(
              cues: [
                for (final cue in cues)
                  if (now(cue.index) case final at?) at
              ],
              raised: !raised)))),
      MenuEntry(
          l10n.captionsPosition,
          () => unawaited(showCaptionPositionPopover(context,
              position: at,
              app: _app,
              layer: layer,
              cues: cues,
              now: now,
              onEdited: _edited))),
      MenuEntry.divider(),
      MenuEntry(l10n.delete, () => _remove(_picks)),
    ]));
  }
}

typedef _ShownCaption = ({_CaptionSource source, int index, CaptionRow row});

class _CaptionSource {
  BridgeLayerEntry entry;
  int order;
  final CaptionTrack track;
  final (int, int) fps;
  final GroupClock? clock;
  late final rows = [
    for (final cue in track.cues)
      for (final span in captionSpans(cue, fps, clock))
        CaptionRow.of(cue, fps, span),
  ];

  late final _first = {
    for (final (i, row) in rows.indexed)
      if (i == 0 || rows[i - 1].index != row.index) row.index: i,
  };

  int rowAt(int at, double frame) {
    if (rows.length == track.length) return at;
    final cue = track.cues[at].index;
    var row = _first[cue] ?? at;
    while (row + 1 < rows.length &&
        rows[row + 1].index == cue &&
        rows[row].shown.to <= frame) {
      row++;
    }
    return row;
  }

  final cursor =
      ValueNotifier<CaptionCursor>((cue: null, spoken: null, word: null));
  UuidValue get id => entry.layer.internallayerId;
  _CaptionSource(this.entry, this.order, this.track, this.fps)
      : clock = clockOf(entry.layer);
}
