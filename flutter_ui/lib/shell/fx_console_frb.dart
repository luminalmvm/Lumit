// The Ctrl+Space console: one search popover floating where the pointer is.
//
// **In plain terms.** One box, three bands, top to bottom: a search row (the
// magnifier, the query, and a kicker naming the key that opened it), a strip
// of category kickers to browse by, and the matching rows, grouped under small
// inline kicker headings, the Settings-nav grammar. The radial ring the
// console used to raise, and the hush it drew over the work, are gone by the
// owner's ruling: the list is the offer, open from the first frame, and typing
// narrows it.
//
// The console opens **where the mouse is**, so the eye never travels: type
// "gau", press Enter, and Gaussian blur is on every selected layer. The search
// half is modelled on Video Copilot's FX Console — including its **snapshot**
// button, which writes the frame on screen to a PNG so two versions of a look
// can be compared without setting up an export.
//
// The graph opens this same surface — Ctrl+Space with the canvas focused, or a
// wire let go over empty ground: what a caller contributes is the list and
// the kicker naming its key.
//
// **The console applies things; it does not know how.** Every entry carries a
// callback the caller supplied, exactly as the command palette does (docs/07
// §12), so this file holds no idea about the document and cannot drift out of
// step with what the menus do.

import 'dart:async';

import 'package:flutter/gestures.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';

import '../icons/icons.dart';
import '../icons/lumit_icon.dart' as glyph;
import '../icons/lumit_icons.dart';
import '../l10n/strings.dart';
import '../panels/timeline_extras_frb.dart' show showMenuAt;
import '../state/external_links.dart' show openExternalLink;
import '../theme/theme.dart';
import '../widgets/controls.dart';
import '../widgets/edge_fade.dart';
import '../widgets/escape_ladder.dart';

/// Where the pointer last was, in global coordinates — recorded by the shell
/// on every hover, move and press, because the keyboard event that opens the
/// console carries no position and the popover opens on the mouse. Null until
/// the pointer has ever been seen, which falls back to centre.
Offset? lastKnownPointerPosition;

enum FxConsoleKind {
  effect,

  composition,
}

class FxConsoleEntry {
  final String label;
  final FxConsoleKind kind;

  final String? group;
  final VoidCallback run;

  final bool? favourite;
  final VoidCallback? onFavourite;

  final String? manual;

  /// A saved preset's library rows, where the row is one: Rename and Delete
  /// only on the user's own.
  final VoidCallback? onRename;
  final VoidCallback? onReveal;
  final VoidCallback? onDelete;

  /// Its Move to row, built by the caller, which knows the library's groups.
  final Widget Function(VoidCallback closeMenu)? moveTo;

  const FxConsoleEntry({
    required this.label,
    required this.kind,
    required this.run,
    this.group,
    this.favourite,
    this.onFavourite,
    this.manual,
    this.onRename,
    this.onReveal,
    this.onDelete,
    this.moveTo,
  });
}

class FxConsoleModel {
  final List<FxConsoleEntry> entries;
  final Future<List<FxConsoleEntry>>? presets;

  /// Save the frame on screen as a PNG. Null where there is nothing to save
  /// (no composition open), which greys the button.
  final VoidCallback? onSnapshot;

  /// The key that opened this — drawn as a kicker at the search row's right
  /// end, the way the drawing has it ("Ctrl+Space" wherever a key did; null
  /// for a console a gesture summoned, which draws nothing).
  final String? keyHint;

  const FxConsoleModel({
    required this.entries,
    this.presets,
    this.onSnapshot,
    this.keyHint,
  });
}

/// Show the console over the work, its search row on [anchor] (global
/// coordinates — normally [lastKnownPointerPosition]). Null anchors fall back
/// to the middle of the window, which is where a pointer nobody has moved yet
/// would be guessed to be.
///
/// Its own overlay entry rather than `showLumitModal`: no box chrome, no
/// dimmed backdrop — the work stays fully visible because the work is what
/// the console acts on (the scrim went with the ring, owner's ruling).
Future<void> showFxConsoleFrb({
  required BuildContext context,
  required FxConsoleModel model,
  Offset? anchor,
}) {
  final overlay = Overlay.of(context);
  final completer = Completer<void>();
  late OverlayEntry entry;
  void close() {
    if (completer.isCompleted) return;
    completer.complete();
    entry.remove();
  }

  // The anchor arrives in window coordinates and the console is laid out in
  // the overlay's own space, which is not the same space at any UI scale but
  // 100% — so it is converted here, exactly as a popup's is.
  final at = anchor == null ? null : overlayLocal(context, anchor);
  entry = OverlayEntry(
    // It opens where the pointer is and takes the keyboard from its first
    // frame. Closing it is immediate (docs/15 §8).
    builder: (context) => Entrance(
      spec: ThemeScope.of(context).motion.popup,
      leads: true,
      child: _FxConsole(model: model, anchor: at, onClose: close),
    ),
  );
  overlay.insert(entry);
  return completer.future;
}

/// Put the console on screen as a thing to look at, and answer what takes it
/// down again.
///
/// It is the same popover with the same list, but it is shown and not used:
/// it takes no key, no click and no rung of the Escape ladder, and the panels'
/// own keys are not stood down for it. The guided tour shows the node search
/// this way (shell/tour_frb.dart), so the user sees the real one without the
/// tour and the console both wanting the keyboard.
VoidCallback showFxConsoleExhibitFrb({
  required BuildContext context,
  required FxConsoleModel model,
  Offset? anchor,
}) {
  final at = anchor == null ? null : overlayLocal(context, anchor);
  final entry = OverlayEntry(
    builder: (context) => Entrance(
      spec: ThemeScope.of(context).motion.popup,
      leads: true,
      child:
          _FxConsole(model: model, anchor: at, onClose: () {}, exhibit: true),
    ),
  );
  Overlay.of(context).insert(entry);
  return () {
    if (entry.mounted) entry.remove();
  };
}

/// How well `needle` matches `haystack` as a subsequence, or null for no
/// match. Lower is better. Shared shape with the command palette's ranking
/// (docs/07 §12): earlier and tighter wins, so the thing half-remembered comes
/// to the top rather than a coincidence further down.
int? fxConsoleScore(String needle, String haystack) {
  if (needle.isEmpty) return 0;
  final lower = haystack.toLowerCase();
  var at = 0;
  var first = -1;
  var last = 0;
  for (final rune in needle.toLowerCase().runes) {
    final found = lower.indexOf(String.fromCharCode(rune), at);
    if (found < 0) return null;
    if (first < 0) first = found;
    last = found;
    at = found + 1;
  }
  return (last - first) + first;
}

/// The matching entries, effects first and compositions after. Ranked within
/// each kind, never across it: a comp is never allowed to outrank an effect,
/// because the reason to open this window is nearly always an effect.
List<FxConsoleEntry> fxConsoleMatches(
    List<FxConsoleEntry> entries, String query) {
  final needle = query.trim();
  final scored = <(int, int, int, FxConsoleEntry)>[];
  for (var i = 0; i < entries.length; i++) {
    final entry = entries[i];
    final score = fxConsoleScore(needle, entry.label);
    if (score == null) continue;
    // Kind first, then relevance, then the declared order so the ranking is
    // stable for equal scores rather than depending on the sort.
    scored.add((entry.kind.index, score, i, entry));
  }
  scored.sort((a, b) {
    final byKind = a.$1.compareTo(b.$1);
    if (byKind != 0) return byKind;
    final byScore = a.$2.compareTo(b.$2);
    return byScore != 0 ? byScore : a.$3.compareTo(b.$3);
  });
  return [for (final entry in scored) entry.$4];
}

class _FxConsole extends StatefulWidget {
  final FxConsoleModel model;
  final Offset? anchor;
  final VoidCallback onClose;

  final bool exhibit;
  const _FxConsole({
    required this.model,
    required this.anchor,
    required this.onClose,
    this.exhibit = false,
  });

  @override
  State<_FxConsole> createState() => _FxConsoleState();
}

// The popover's manifest, from the approved board (Console.dc.html): each
// band's height and inset. The width is the board's 320 as a floor, grown to
// fit the category strip — see [_FxConsoleState._width].
const double _popWidth = 320;
const double _popWidthMax = 720;
const double _searchRowHeight = 28;
const double _stripHeight = 22;
const double _rowHeight = 26;
const double _headingHeight = 20;
const double _margin = 8;
const double _listMax = 260;

class _FxConsoleState extends State<_FxConsole> {
  final TextEditingController _query = TextEditingController();
  late List<FxConsoleEntry> _entries;

  /// The search field's focus, held here because the console steers it: the
  /// field is focused on open and *kept* focused for the console's whole life,
  /// so anything typed while the console is up lands in the box.
  final FocusNode _queryFocus = FocusNode(debugLabel: 'fx-console-query');
  int _highlighted = 0;

  String? _category;

  final ScrollController _strip = ScrollController();
  final ScrollController _rows = ScrollController();

  @override
  void initState() {
    super.initState();
    _entries = widget.model.entries;
    widget.model.presets?.then((items) {
      if (!mounted || items.isEmpty) return;
      final selected = _highlighted > 0 ? _matches.elementAtOrNull(_highlighted) : null;
      setState(() {
        _entries = [...items, ...widget.model.entries];
        if (selected != null) _highlighted = _matches.indexOf(selected);
      });
    }, onError: (Object _) {});
    _query.addListener(() => setState(() => _highlighted = 0));
    _query.addListener(_toTop);
    if (widget.exhibit) return;
    // Escape has to work with focus anywhere. A handler on the search field's
    // node covers only the field, so this claims the ladder's dialogue rung
    // for the console's lifetime (widgets/escape_ladder.dart): one press is
    // one step back, and a menu raised over the console is what that press
    // takes first.
    _escapeRelease = EscapeLadder.register(EscapeRung.dialog, _escapeAnywhere);
    // While the console is up, the keyboard is the console's: the panels'
    // hardware-keyboard commands stand down exactly as they do for a dialogue,
    // so a keystroke meant for the search box can never rename a layer
    // underneath.
    markModalMounted();
    // And the search box owns typing outright: focused now — deterministic,
    // where `autofocus` lost a race against the shell's own scope — and
    // re-taken the moment anything else grabs focus, for as long as the
    // console is open. The only ways out are Escape and a click outside,
    // both of which close the whole console.
    _queryFocus.addListener(_keepFocus);
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (mounted) _queryFocus.requestFocus();
    });
  }

  @override
  void dispose() {
    _escapeRelease?.call();
    _escapeRelease = null;
    if (!widget.exhibit) markModalUnmounted();
    _queryFocus
      ..removeListener(_keepFocus)
      ..dispose();
    _query.dispose();
    _strip.dispose();
    _rows.dispose();
    super.dispose();
  }

  void _keepFocus() {
    if (mounted && !_queryFocus.hasFocus) _queryFocus.requestFocus();
  }

  VoidCallback? _escapeRelease;

  bool _escapeAnywhere() {
    _back();
    return true;
  }

  /// The inline heading a row files under (owner ruling, 2026-08-31): its own
  /// group, a comp under Compositions, and nothing for a caller whose entries
  /// carry no groups at all — the shader graph's list stays headingless.
  String? _headingOf(FxConsoleEntry entry) =>
      entry.group ??
      (entry.kind == FxConsoleKind.composition
          ? l10n.fxConsoleCompositions
          : null);

  /// The matches, ranked by the query, narrowed to the strip's category, and
  /// then gathered so each heading's rows sit together: the best match's
  /// group leads, and within a group the ranking holds. The category compares
  /// against the entry's own group, so the strip needs no idea of what the
  /// groups mean.
  List<FxConsoleEntry> get _matches {
    // A Dart map keeps insertion order, so first appearance in rank order is
    // the group order.
    final buckets = <String?, List<FxConsoleEntry>>{};
    for (final entry in fxConsoleMatches(_entries, _query.text)) {
      if (_category != null && entry.group != _category) continue;
      (buckets[_headingOf(entry)] ??= []).add(entry);
    }
    return [for (final bucket in buckets.values) ...bucket];
  }

  /// Every group the entries carry, in first-appearance order — the browse
  /// groupings the strip offers after All (the drivers are filed under
  /// Controls before they ever get here).
  List<String> get _groups {
    final seen = <String>[];
    for (final entry in _entries) {
      final group = entry.group;
      if (group != null && !seen.contains(group)) seen.add(group);
    }
    return seen;
  }

  void _toTop() {
    if (_rows.hasClients) _rows.jumpTo(0);
    setState(() => _highlighted = 0);
  }

  void _step(int by, List<FxConsoleEntry> matches) {
    if (matches.isEmpty) return;
    final to = (_highlighted + by) % matches.length;
    setState(() => _highlighted = to);
    if (!_rows.hasClients) return;
    var top = 0.0;
    var above = 0.0;
    for (var i = 0; i <= to; i++) {
      final heading = _headingOf(matches[i]);
      final headed = heading != null &&
          (i == 0 || heading != _headingOf(matches[i - 1]));
      above = headed ? _headingHeight : 0;
      if (i < to) top += above + _rowHeight;
    }
    final position = _rows.position;
    final bottom = top + above + _rowHeight - position.viewportDimension;
    if (position.pixels > top) _rows.jumpTo(top);
    if (position.pixels < bottom) _rows.jumpTo(bottom);
  }

  void _runHighlighted(List<FxConsoleEntry> matches) {
    if (matches.isEmpty) return;
    final entry = matches[_highlighted.clamp(0, matches.length - 1)];
    widget.onClose();
    entry.run();
  }

  /// One step out: typed text clears first, then the console closes — so
  /// Escape always retreats by exactly one decision.
  void _back() {
    if (_query.text.trim().isNotEmpty) {
      _query.clear();
    } else {
      widget.onClose();
    }
  }

  /// The strip's own kicker face — one definition, so the measurement below
  /// and the drawing cannot disagree about a pixel.
  TextStyle _kickerStyle(LumitTheme t) =>
      t.kicker.copyWith(letterSpacing: 0.54);

  /// The popover's width: the board's 320 as the floor, grown so every
  /// category kicker in the strip fits without truncation (the longest set is
  /// the whole effect catalogue's groupings plus Presets), and capped at
  /// [_popWidthMax] — past the cap the strip scrolls sideways rather than
  /// clipping, since a plugin may declare any number of groupings.
  double _width(LumitTheme t) {
    double text(String label) {
      final painter = TextPainter(
        text: TextSpan(text: label, style: _kickerStyle(t)),
        textDirection: TextDirection.ltr,
      )..layout();
      final width = painter.width;
      painter.dispose();
      return width;
    }

    // The strip's row: 10 padding each side, All, then 10 of air before each
    // group — the same numbers [_categoryStrip] lays out with.
    var strip = 20 + text(l10n.fxConsoleAll);
    for (final group in _groups) {
      strip += 10 + text(group);
    }
    return strip.clamp(_popWidth, _popWidthMax);
  }

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    final matches = _matches;
    final width = _width(t);

    final console = Focus(
      onKeyEvent: (node, event) {
        if (event is KeyUpEvent) return KeyEventResult.ignored;
        switch (event.logicalKey) {
          case LogicalKeyboardKey.arrowDown:
            _step(1, matches);
            return KeyEventResult.handled;
          case LogicalKeyboardKey.arrowUp:
            _step(-1, matches);
            return KeyEventResult.handled;
          case LogicalKeyboardKey.enter when event is KeyDownEvent:
          case LogicalKeyboardKey.numpadEnter when event is KeyDownEvent:
            _runHighlighted(matches);
            return KeyEventResult.handled;
          // Escape is deliberately absent: [_escapeAnywhere] owns it, so it
          // works with focus anywhere and never fires twice.
          default:
            return KeyEventResult.ignored;
        }
      },
      // LayoutBuilder, not MediaQuery: what matters is the room the overlay
      // actually has (the showLumitPopup lesson).
      child: LayoutBuilder(
        builder: (context, box) {
          final anchor =
              widget.anchor ?? Offset(box.maxWidth / 2, box.maxHeight / 2);
          // The search row lands on the pointer, pulled in so the whole
          // popover fits, its longest list included: a pointer near the
          // bottom lifts the console rather than cutting its list short.
          final left = _fit(
              anchor.dx - width / 2, _margin, box.maxWidth - width - _margin);
          final top = _fit(
              anchor.dy - _searchRowHeight / 2,
              _margin,
              box.maxHeight -
                  _searchRowHeight -
                  _stripHeight -
                  _listMax -
                  _margin);
          final room = box.maxHeight -
              top -
              _margin -
              _searchRowHeight -
              _stripHeight;
          return Stack(
            children: [
              // Invisible, not a scrim (owner's ruling: the hush went with the
              // ring): the work stays untouched underneath, and this only
              // catches the click that means "never mind".
              Positioned.fill(
                key: const ValueKey('fx-console-away'),
                child: GestureDetector(
                  behavior: HitTestBehavior.opaque,
                  onTap: widget.onClose,
                  onSecondaryTap: widget.onClose,
                ),
              ),
              Positioned(
                key: const ValueKey('fx-console-bar'),
                left: left,
                top: top,
                width: width,
                child: _popover(t, matches, room),
              ),
            ],
          );
        },
      ),
    );
    return widget.exhibit ? IgnorePointer(child: console) : console;
  }

  static double _fit(double v, double lo, double hi) =>
      hi < lo ? lo : (v < lo ? lo : (v > hi ? hi : v));

  Widget _popover(LumitTheme t, List<FxConsoleEntry> matches, double room) =>
      Container(
        padding: const EdgeInsets.all(1),
        decoration: t.m.overlayBox(context),
        child: Entrance.content(
          spec: ThemeScope.of(context).motion.content,
          rise: ThemeScope.of(context).motion.contentRise,
          blur: ThemeScope.of(context).motion.contentBlur,
          child: Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              _searchRow(t, matches),
              if (_groups.isNotEmpty) ...[
                Container(height: 1, color: t.hairline),
                _categoryStrip(t),
              ],
              Container(height: 1, color: t.hairline),
              Padding(
                padding: const EdgeInsets.symmetric(vertical: 4),
                child: _list(t, matches, room),
              ),
            ],
          ),
        ),
      );

  Widget _searchRow(LumitTheme t, List<FxConsoleEntry> matches) => Container(
        height: _searchRowHeight,
        padding: const EdgeInsets.symmetric(horizontal: 10),
        child: Row(
          children: [
            glyph.LumitIcon(LumitIcons.search,
                size: iconSize, colour: t.textMuted),
            const SizedBox(width: 8),
            Expanded(
              child: HouseTextField(
                key: const ValueKey('fx-console-query'),
                controller: _query,
                width: 200,
                frameless: true,
                padding: EdgeInsets.zero,
                focusNode: _queryFocus,
                style: t.bodyPrimary,
                hint: l10n.fxConsoleHint,
                onSubmitted: (_) => _runHighlighted(matches),
              ),
            ),
            if (widget.model.keyHint case final hint?) ...[
              const SizedBox(width: 8),
              Text(hint,
                  key: const ValueKey('fx-console-key'),
                  style: t.kicker.copyWith(letterSpacing: 0.54)),
            ],
            // The snapshot button, folded in from the old bar: one press
            // writes the frame on screen to a PNG, so two versions of a look
            // can be compared without setting an export up. The board draws no
            // home for it; the row's end is where FX Console keeps its own.
            const SizedBox(width: 8),
            LumitTooltip(
              message: l10n.fxConsoleSnapshotTip,
              child: HouseButton(
                key: const ValueKey('fx-console-snapshot'),
                small: true,
                frameless: true,
                padding: const EdgeInsets.symmetric(horizontal: 2),
                onPressed: widget.model.onSnapshot == null
                    ? null
                    : () {
                        widget.onClose();
                        widget.model.onSnapshot!();
                      },
                child: lumitIcon(LumitIcon.snapshot,
                    size: iconSize, color: t.textSecondary),
              ),
            ),
          ],
        ),
      );

  /// The strip of category kickers: All, then every group the entries carry.
  /// The chosen one reads at full strength; choosing narrows the list to that
  /// group, and All lets everything back in. The popover is sized so the whole
  /// strip fits ([_width]); the scroll view is the ceiling for a plugin
  /// catalogue past the cap, never a truncation.
  Widget _categoryStrip(LumitTheme t) => Container(
        height: _stripHeight,
        padding: const EdgeInsets.symmetric(horizontal: 10),
        // A strip past the cap shows its thumb, and a plain wheel moves it
        // sideways. Flutter only moves a sideways view with Shift held, which
        // nobody would guess here.
        child: Listener(
          onPointerSignal: (event) {
            if (event is! PointerScrollEvent) return;
            GestureBinding.instance.pointerSignalResolver.register(event, (e) {
              if (e is! PointerScrollEvent || !_strip.hasClients) return;
              final p = _strip.position;
              _strip.jumpTo((p.pixels + e.scrollDelta.dy)
                  .clamp(p.minScrollExtent, p.maxScrollExtent));
            });
          },
          child: HouseScrollbar(
            controller: _strip,
            thumbVisibility: true,
            thickness: 2,
            crossAxisMargin: 0,
            child: EdgeFade(
              child: SingleChildScrollView(
                controller: _strip,
                scrollDirection: Axis.horizontal,
                child: Row(
                  children: [
                    _categoryKicker(t,
                        label: l10n.fxConsoleAll, category: null),
                    for (final group in _groups) ...[
                      const SizedBox(width: 10),
                      _categoryKicker(t, label: group, category: group),
                    ],
                  ],
                ),
              ),
            ),
          ),
        ),
      );

  Widget _categoryKicker(LumitTheme t,
      {required String label, required String? category}) {
    final chosen = _category == category;
    return HoverMark(
      builder: (context, lit) => GestureDetector(
        key: ValueKey<String>('fx-console-cat-${category ?? '*all'}'),
        behavior: HitTestBehavior.opaque,
        onTap: () {
          _category = category;
          _toTop();
        },
        child: Text(label,
            style: _kickerStyle(t).copyWith(
                color: chosen
                    ? t.textPrimary
                    : Color.lerp(t.textMuted, t.textPrimary, lit))),
      ),
    );
  }

  Widget _list(LumitTheme t, List<FxConsoleEntry> matches, double room) {
    if (matches.isEmpty) {
      return Container(
        height: _rowHeight,
        alignment: AlignmentDirectional.centerStart,
        padding: const EdgeInsets.symmetric(horizontal: 10),
        child: Text(l10n.noEffectsMatch,
            style: t.small.copyWith(color: t.textMuted)),
      );
    }
    // The rows under their inline headings (the Settings-nav grammar): a
    // heading wherever the group changes — [_matches] has already gathered
    // each group's rows together — and none at all for a headingless caller.
    // Only entry rows are keyboard-reachable: [_highlighted] indexes
    // [matches], which the headings are not in, so the arrows skip them by
    // construction.
    final rows = <Widget>[];
    String? last;
    for (var i = 0; i < matches.length; i++) {
      final entry = matches[i];
      final heading = _headingOf(entry);
      if (heading != null && heading != last) {
        rows.add(GestureDetector(
          behavior: HitTestBehavior.opaque,
          onSecondaryTapUp: (d) => showMenuAt<void>(
            context: context,
            position: d.globalPosition,
            rows: (close) => [
              for (final (word, group) in [
                (l10n.fxConsoleAll, null),
                (heading, heading),
              ])
                MenuRow(
                  onPressed: () {
                    close(null);
                    _category = group;
                    _toTop();
                  },
                  child: MenuLabel(word, ticked: _category == group),
                ),
            ],
          ),
          child: Container(
            key: ValueKey<String>('fx-console-head-$heading'),
            height: _headingHeight,
            padding: const EdgeInsets.symmetric(horizontal: 10),
            alignment: AlignmentDirectional.centerStart,
            child: Text(t.kickerCase(heading), style: _kickerStyle(t)),
          ),
        ));
      }
      last = heading;
      rows.add(_entryRow(t, entry, hot: i == _highlighted));
    }
    return ConstrainedBox(
      constraints: BoxConstraints(maxHeight: room.clamp(48.0, _listMax)),
      child: ListView(controller: _rows, shrinkWrap: true, children: rows),
    );
  }

  void _entryMenu(FxConsoleEntry entry, Offset at) => showMenuAt<void>(
        context: context,
        position: at,
        rows: (close) => [
          MenuRow(
            onPressed: () {
              close(null);
              widget.onClose();
              entry.run();
            },
            child: MenuLabel(
                entry.kind == FxConsoleKind.composition
                    ? l10n.graphOpenComp
                    : l10n.effectAddToSelected),
          ),
          if (entry.onFavourite case final star?)
            MenuRow(
              onPressed: () {
                close(null);
                star();
              },
              child: MenuLabel(l10n.tipFavourite,
                  ticked: entry.favourite ?? false),
            ),
          if (entry.manual case final page?)
            MenuRow(
              onPressed: () {
                close(null);
                openExternalLink(page);
              },
              child: MenuLabel(l10n.effectManualPage),
            ),
          if (entry.onReveal != null) const MenuDivider(),
          if (entry.onRename case final rename?)
            _libraryRow(close, l10n.renameEllipsis, rename),
          if (entry.onReveal case final reveal?)
            _libraryRow(close, l10n.projectShowInFolder, reveal),
          // A pick there closes the console too, as its path has moved.
          if (entry.moveTo case final moveTo?)
            moveTo(() {
              close(null);
              widget.onClose();
            }),
          if (entry.onDelete case final delete?) ...[
            const MenuDivider(),
            _libraryRow(close, l10n.delete, delete),
          ],
        ],
      );

  /// A saved preset's library row. The console goes first, as the list it
  /// shows would be out of date.
  Widget _libraryRow(
          void Function(void) close, String label, VoidCallback act) =>
      MenuRow(
        onPressed: () {
          close(null);
          widget.onClose();
          act();
        },
        child: MenuLabel(label),
      );

  Widget _entryRow(LumitTheme t, FxConsoleEntry entry, {required bool hot}) =>
      HoverFill(
        selected: hot,
        child: GestureDetector(
          key: ValueKey<String>('fx-console-item-${entry.label}'),
          behavior: HitTestBehavior.opaque,
          onTap: () {
            widget.onClose();
            entry.run();
          },
          onSecondaryTapUp: (d) => _entryMenu(entry, d.globalPosition),
          child: Container(
            height: _rowHeight,
            padding: const EdgeInsets.symmetric(horizontal: 10),
            child: Row(
              children: [
                Expanded(
                  child: Text(entry.label,
                      overflow: TextOverflow.ellipsis,
                      style: hot ? t.bodyPrimary : t.body),
                ),
              ],
            ),
          ),
        ),
      );
}
