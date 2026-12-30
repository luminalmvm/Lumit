// The Transcript panel's results bar: a search, the filler words, the long
// pauses or one speaker's words, walked one at a time, with the actions that
// take them out.
//
// The bar holds what is found and which result is in hand; the panel does
// the edits, so every action here is a callback into it.

import 'package:flutter/widgets.dart';

import '../icons/lumit_icon.dart' as glyph;
import '../icons/lumit_icons.dart';
import '../l10n/strings.dart';
import '../state/settings.dart';
import '../widgets/controls.dart';
import 'transcript_text.dart';

enum TranscriptFindMode { search, fillers, pauses, speakers }

class TranscriptFind extends ChangeNotifier {
  TranscriptFindMode? mode;
  final TextEditingController query = TextEditingController();
  final TextEditingController replace = TextEditingController();
  final FocusNode queryFocus = FocusNode();

  List<(int, int)> results = const [];
  int current = -1;

  Map<int, List<TranscriptMatchPart>> foundTokens = const {};

  /// The fillers Keep passed over, by [TranscriptToken.identity], which
  /// outlives the token indices an edit shifts.
  final Set<Object> kept = {};

  String? speaker;

  int speakerIndex(TranscriptModel model) =>
      model.speakers.indexWhere((s) => s.id == speaker);

  bool replaceOpen = false;
  bool matchCase = false;
  bool whole = false;
  TranscriptSelection? scope;
  List<({int first, int until, int start, int end})> hits = const [];

  void toggleReplace() {
    replaceOpen = !replaceOpen;
    notifyListeners();
  }

  /// The result in hand's first word and where it started, so it is found
  /// again after an edit moves everything, or the next one is when it has
  /// gone.
  Object? _currentKey;
  int? _currentStart;
  int? _currentOffset;

  void _hold(TranscriptModel model) {
    if (current < 0) return;
    final t = model.tokens[results[current].$1];
    _currentKey = t.identity;
    _currentStart = t.startFrame;
    _currentOffset = mode == TranscriptFindMode.search ? hits[current].start : null;
  }

  void passCurrent(TranscriptModel model) {
    final range = currentRange;
    if (range == null) return;
    _currentKey = null;
    _currentStart = model.tokens[range.$2 - 1].endFrame;
  }

  bool get isOpen => mode != null;

  void show(TranscriptFindMode to) {
    if (mode != to) {
      mode = to;
      kept.clear();
      current = -1;
      _currentKey = null;
      _currentStart = null;
    }
    notifyListeners();
  }

  void close() {
    scope = null;
    mode = null;
    results = const [];
    foundTokens = const {};
    current = -1;
    _currentKey = null;
    _currentStart = null;
    query.clear();
    notifyListeners();
  }

  void refresh(TranscriptModel model, InterfaceSettings s) {
    final m = mode;
    if (m == null) return;
    if (m == TranscriptFindMode.search) {
      hits = model
          .matches(query.text, matchCase: matchCase, whole: whole)
          .where((hit) =>
              scope == null ||
              scope!.ranges.any((r) => r.$1 <= hit.first && r.$2 >= hit.until))
          .toList();
    }
    results = switch (m) {
      TranscriptFindMode.search => [
          for (final hit in hits) (hit.first, hit.until)
        ],
      TranscriptFindMode.fillers => [
          for (final i in model.fillers(
            hesitations: s.transcriptHesitations,
            phrases: s.transcriptPhrases,
            repeats: s.transcriptRepeats,
            retakes: s.transcriptRetakes,
            skipTight: s.transcriptSkipTight,
          ))
            if (!kept.contains(model.tokens[i].identity)) (i, i + 1),
        ],
      TranscriptFindMode.pauses => [
          for (final i in model.pauses(s.transcriptLongerThanMs))
            if (!kept.contains(model.tokens[i].identity)) (i, i + 1),
        ],
      TranscriptFindMode.speakers => _runs(model.saidBy(speakerIndex(model))),
    };
    if (results.isEmpty) {
      current = -1;
    } else if (_currentStart case final start?) {
      int away(int i) =>
          (model.tokens[results[i].$1].startFrame - start).abs();
      bool same(int i) =>
          _currentOffset == null || hits[i].start == _currentOffset;
      current = -1;
      for (final (i, r) in results.indexed) {
        if (model.tokens[r.$1].identity != _currentKey) continue;
        if (current < 0 ||
            (same(i) && !same(current)) ||
            (same(i) == same(current) && away(i) < away(current))) {
          current = i;
        }
      }
      if (current < 0) {
        current = results
            .indexWhere((r) => model.tokens[r.$1].startFrame >= start);
        if (current < 0) current = _currentKey == null ? 0 : results.length - 1;
      }
    } else {
      current = current.clamp(-1, results.length - 1);
    }
    _hold(model);
    foundTokens = {};
    for (final (result, (a, b)) in results.indexed) {
      final match = m == TranscriptFindMode.search ? hits[result] : null;
      for (var i = a; i < b; i++) {
        if (match != null && !model.tokens[i].isWord) continue;
        (foundTokens[i] ??= []).add((
          result: result,
          start: i == a ? match?.start ?? 0 : 0,
          end: i == b - 1 ? match?.end : null,
        ));
      }
    }
    notifyListeners();
  }

  void step(TranscriptModel model, int by) {
    if (results.isEmpty) return;
    current = current < 0
        ? (by > 0 ? 0 : results.length - 1)
        : (current + by) % results.length;
    _hold(model);
    notifyListeners();
  }

  (int, int)? get currentRange =>
      current >= 0 && current < results.length ? results[current] : null;


  static List<(int, int)> _runs(List<int> tokens) {
    final runs = <(int, int)>[];
    for (final i in tokens) {
      if (runs.isNotEmpty && runs.last.$2 == i) {
        runs.last = (runs.last.$1, i + 1);
      } else {
        runs.add((i, i + 1));
      }
    }
    return runs;
  }

  @override
  void dispose() {
    query.dispose();
    replace.dispose();
    queryFocus.dispose();
    super.dispose();
  }
}

class TranscriptFindActions {
  final VoidCallback? scope;
  final VoidCallback previous;
  final VoidCallback next;
  final VoidCallback close;
  final VoidCallback delete;
  final VoidCallback deleteAll;
  final VoidCallback selectAll;
  final VoidCallback keep;
  final VoidCallback shorten;
  final VoidCallback shortenAll;
  final VoidCallback replace;
  final VoidCallback replaceAll;
  final ValueChanged<bool> setLift;
  final void Function(TranscriptFiller kind, bool on) setFiller;
  final ValueChanged<bool> setSkipTight;
  final ValueChanged<int> setLongerThanMs;
  final ValueChanged<int> setShortenToMs;
  final ValueChanged<int> setSpeaker;

  const TranscriptFindActions({
    this.scope,
    required this.previous,
    required this.next,
    required this.close,
    required this.delete,
    required this.deleteAll,
    required this.selectAll,
    required this.keep,
    required this.shorten,
    required this.shortenAll,
    required this.replace,
    required this.replaceAll,
    required this.setLift,
    required this.setFiller,
    required this.setSkipTight,
    required this.setLongerThanMs,
    required this.setShortenToMs,
    required this.setSpeaker,
  });
}

class TranscriptFindBar extends StatelessWidget {
  final TranscriptFind find;
  final TranscriptModel model;
  final InterfaceSettings settings;
  final TranscriptFindActions actions;

  const TranscriptFindBar({
    super.key,
    required this.find,
    required this.model,
    required this.settings,
    required this.actions,
  });

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    final mode = find.mode;
    if (mode == null) return const SizedBox.shrink();
    final count = find.results.length;
    final n = find.current < 0 ? 0 : find.current + 1;
    final some = count > 0;
    final one = find.currentRange != null;
    Widget button(String key, String label, VoidCallback? press,
            {bool on = false}) =>
        HouseButton(
          key: ValueKey<String>(key),
          small: true,
          frameless: !on,
          active: on,
          padding: const EdgeInsets.symmetric(horizontal: 6),
          onPressed: press,
          child: Text(label),
        );
    Widget arrow(String key, String tip, AxisDirection dir, VoidCallback go) =>
        LumitTooltip(
          message: tip,
          action: dir == AxisDirection.up
              ? 'transcript.find.prev'
              : 'transcript.find.next',
          child: HouseButton(
            key: ValueKey<String>(key),
            small: true,
            frameless: true,
            padding: const EdgeInsets.symmetric(horizontal: 4),
            onPressed: count == 0 ? null : go,
            child: Caret(colour: t.textSecondary, direction: dir),
          ),
        );
    Widget labelled(String label, Widget field) =>
        Row(mainAxisSize: MainAxisSize.min, children: [
          Flexible(
              child: Text(label,
                  style: t.body, overflow: TextOverflow.ellipsis, maxLines: 1)),
          const SizedBox(width: 6),
          field,
        ]);
    final controls = <Widget>[
      ...switch (mode) {
        TranscriptFindMode.search => [
            button('transcript-match-case', l10n.captionsMatchCase, () {
              find.matchCase = !find.matchCase;
              find.refresh(model, settings);
            }, on: find.matchCase),
            button('transcript-whole', l10n.captionsWholeWord, () {
              find.whole = !find.whole;
              find.refresh(model, settings);
            }, on: find.whole),
            if (actions.scope != null)
              button('transcript-scope', l10n.speechScope, actions.scope,
                  on: find.scope != null),
          ],
        TranscriptFindMode.fillers => [
            for (final (kind, label, key) in [
              (TranscriptFiller.hesitation, l10n.transcriptHesitations,
                  'transcript-chip-hesitations'),
              (TranscriptFiller.phrase, l10n.transcriptPhrases,
                  'transcript-chip-phrases'),
              (TranscriptFiller.repeat, l10n.transcriptRepeats,
                  'transcript-chip-repeats'),
              (TranscriptFiller.retake, l10n.transcriptRetakes,
                  'transcript-chip-retakes'),
            ])
              button(
                key,
                '$label ${_countOf(kind)}',
                () => actions.setFiller(kind, !_fillerOn(kind)),
                on: _fillerOn(kind),
              ),
            HouseCheckbox(
              key: const ValueKey('transcript-skip-tight'),
              value: settings.transcriptSkipTight,
              label: l10n.transcriptSkipTight,
              onChanged: actions.setSkipTight,
            ),
          ],
        TranscriptFindMode.pauses => [
            labelled(
                l10n.transcriptLongerThan,
                transcriptSeconds('transcript-longer-than',
                    settings.transcriptLongerThanMs, actions.setLongerThanMs)),
            labelled(
                l10n.transcriptShortenTo,
                transcriptSeconds('transcript-shorten-to',
                    settings.transcriptShortenToMs, actions.setShortenToMs)),
          ],
        TranscriptFindMode.speakers => [
            SizedBox(
              width: 140,
              child: BareDropdown<int>(
                key: const ValueKey('transcript-speaker-pick'),
                value: find.speakerIndex(model),
                options: model.speakers.isEmpty
                    ? const [0]
                    : [for (var i = 0; i < model.speakers.length; i++) i],
                label: (i) => i >= 0 && i < model.speakers.length
                    ? model.speakers[i].name
                    : '',
                dense: true,
                onChanged: model.speakers.isEmpty ? null : actions.setSpeaker,
              ),
            ),
          ],
      },
      Row(mainAxisSize: MainAxisSize.min, children: [
        Text(l10n.transcriptCountOf(n, count),
            key: const ValueKey('transcript-count'),
            style: t.mono.copyWith(fontSize: 11)),
        const SizedBox(width: 2),
        arrow('transcript-prev', l10n.transcriptPrevious, AxisDirection.up,
            actions.previous),
        arrow('transcript-next', l10n.transcriptNext, AxisDirection.down,
            actions.next),
      ]),
    ];
    final acts = <Widget>[
      ...switch (mode) {
        TranscriptFindMode.search => [
            button('transcript-delete', l10n.delete, one ? actions.delete : null),
            button('transcript-delete-all', l10n.transcriptDeleteAll,
                some ? actions.deleteAll : null),
            button('transcript-select-all', l10n.menuSelectAll,
                some ? actions.selectAll : null),
          ],
        TranscriptFindMode.fillers => [
            button('transcript-keep', l10n.transcriptKeep,
                one ? actions.keep : null),
            button('transcript-delete', l10n.delete, one ? actions.delete : null),
            button('transcript-delete-all', l10n.transcriptDeleteAll,
                some ? actions.deleteAll : null),
          ],
        TranscriptFindMode.pauses => [
            button('transcript-shorten', l10n.transcriptShorten,
                one ? actions.shorten : null),
            button('transcript-shorten-all', l10n.transcriptShortenAll,
                some ? actions.shortenAll : null),
            button('transcript-delete-all', l10n.transcriptDeleteAll,
                some ? actions.deleteAll : null),
          ],
        TranscriptFindMode.speakers => [
            button('transcript-select-all', l10n.menuSelectAll,
                some ? actions.selectAll : null),
            button('transcript-delete-all', l10n.transcriptDeleteAll,
                some ? actions.deleteAll : null),
          ],
      },
      Row(mainAxisSize: MainAxisSize.min, children: [
        Container(width: 1, height: 14, color: t.hairline),
        const SizedBox(width: 6),
        button('transcript-extract', l10n.transcriptExtract,
            () => actions.setLift(false),
            on: !settings.transcriptLift),
        const SizedBox(width: 2),
        button('transcript-lift', l10n.transcriptLift,
            () => actions.setLift(true),
            on: settings.transcriptLift),
      ]),
      if (mode == TranscriptFindMode.search)
        HouseButton(
          key: const ValueKey('transcript-replace-toggle'),
          small: true,
          frameless: !find.replaceOpen,
          active: find.replaceOpen,
          padding: const EdgeInsets.symmetric(horizontal: 6),
          onPressed: find.toggleReplace,
          child: Row(mainAxisSize: MainAxisSize.min, children: [
            Caret(
                colour: t.textSecondary,
                direction: find.replaceOpen
                    ? AxisDirection.down
                    : AxisDirection.right),
            const SizedBox(width: 4),
            Text(l10n.transcriptReplace),
          ]),
        ),
    ];
    final close = LumitTooltip(
      message: l10n.close,
      child: HouseButton(
        key: const ValueKey('transcript-find-close'),
        small: true,
        frameless: true,
        padding: const EdgeInsets.symmetric(horizontal: 4),
        onPressed: actions.close,
        child:
            glyph.LumitIcon(LumitIcons.close, size: 12, colour: t.textSecondary),
      ),
    );
    final replaceRow = mode == TranscriptFindMode.search && find.replaceOpen
        ? Padding(
            padding: const EdgeInsets.only(top: 4),
            child: Row(children: [
              Expanded(
                child: HouseTextField(
                  key: const ValueKey('transcript-replace'),
                  controller: find.replace,
                  width: double.infinity,
                  hint: l10n.transcriptReplaceHint,
                  onSubmitted: (_) => actions.replace(),
                ),
              ),
              const SizedBox(width: 4),
              button('transcript-replace-one', l10n.transcriptReplace,
                  one ? actions.replace : null),
              const SizedBox(width: 2),
              button('transcript-replace-all', l10n.transcriptReplaceAll,
                  some ? actions.replaceAll : null),
            ]),
          )
        : null;
    return Container(
      key: ValueKey<String>('transcript-find-${mode.name}'),
      decoration: BoxDecoration(
        color: t.surface1,
        border: Border(bottom: BorderSide(color: t.hairline)),
      ),
      padding: const EdgeInsets.fromLTRB(8, 3, 8, 3),
      child: LayoutBuilder(builder: (context, box) {
        final oneRow = box.maxWidth >= 860;
        Widget wrap(List<Widget> children) => Wrap(
              spacing: 4,
              runSpacing: 4,
              crossAxisAlignment: WrapCrossAlignment.center,
              children: children,
            );
        return Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          mainAxisSize: MainAxisSize.min,
          children: [
            Row(children: [
              Expanded(child: wrap(oneRow ? [...controls, ...acts] : controls)),
              const SizedBox(width: 4),
              close,
            ]),
            if (!oneRow) ...[const SizedBox(height: 4), wrap(acts)],
            if (replaceRow != null) replaceRow,
          ],
        );
      }),
    );
  }


  bool _fillerOn(TranscriptFiller kind) => switch (kind) {
        TranscriptFiller.hesitation => settings.transcriptHesitations,
        TranscriptFiller.phrase => settings.transcriptPhrases,
        TranscriptFiller.repeat => settings.transcriptRepeats,
        TranscriptFiller.retake => settings.transcriptRetakes,
        TranscriptFiller.none => false,
      };

  int _countOf(TranscriptFiller kind) => model
      .fillers(
        hesitations: kind == TranscriptFiller.hesitation,
        phrases: kind == TranscriptFiller.phrase,
        repeats: kind == TranscriptFiller.repeat,
        retakes: kind == TranscriptFiller.retake,
        skipTight: settings.transcriptSkipTight,
      )
      .length;
}

Widget transcriptSeconds(String key, int ms, ValueChanged<int> set,
        {bool stageLive = true}) =>
    SizedBox(
      width: 80,
      child: DragValueField(
        key: ValueKey<String>(key),
        value: ms / 1000,
        min: 0,
        max: 10,
        speed: 0.01,
        decimals: 3,
        reading: TranscriptLayout.pauseText,
        stageLive: stageLive,
        onChanged: (v) => set((v * 1000).round()),
      ),
    );
