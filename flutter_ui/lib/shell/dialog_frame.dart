// The shape every popup shares: a title strip, an optional row of page tabs,
// label-left rows inside titled groups, and a footer carrying a factual line
// and the single filled action (§12A.4).
//
// The measurements are the drawings' own, read off their computed styles and
// pinned by `export_metrics_test` / `comp_settings_metrics_test`. A value that
// disagrees with the drawing is a defect (§12A.6).

import 'dart:async';

import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:provider/provider.dart';

import '../icons/lumit_icon.dart' as glyph;
import '../icons/lumit_icons.dart';
import '../l10n/strings.dart';
import '../state/app_state.dart' show LumitState;
import '../theme/theme.dart';
import '../theme/style_sheet.dart';
import '../widgets/controls.dart';
import '../widgets/middle_ellipsis.dart';
import '../widgets/wave.dart';

const double dialogTitleStrip = 30;

const double dialogCloseGlyph = 12;

const double dialogTabRow = 26;
const double dialogTabGap = 2;

/// The footer: 10 above a 24px button and 10 below it, over a hairline.
const double dialogFooterHeight = 45;
const double dialogFooterButton = 24;
const double dialogFooterGap = 12;

/// The air between two **stacked** actions. A footer whose actions will not fit
/// on one line drops them to a column instead of eliding their words (§12A.6's
/// ladder, step 2).
const double dialogFooterStackGap = 8;
const double dialogFooterPad = 10;

const double dialogPadding = 14;

/// A dropdown's closed face, a value well, and a plain button inside the body:
/// 22, the one height §12A.6 gives them in a dialog.
const double dialogControlHeight = 22;

const double dialogGroupGap = 10;

const EdgeInsets dialogBodyPadding =
    EdgeInsets.symmetric(horizontal: dialogPadding, vertical: 10);

const double dialogFoldRow = 28;

const double dialogMonoSize = 10;

/// The frame itself: the overlay surface, with its ring and shadow outside
/// it, so the drawing's 640 is the room inside the frame.
class DialogFrame extends StatelessWidget {
  /// The frame's own width, or null to take the width it is given.
  ///
  /// Every dialog but one states a width, because a dialog is drawn to a
  /// measure. A **resizable** window is the exception: the window around it
  /// has the size, and a frame that fixed its own would win against the
  /// corner grip (the shape settings_window_frb.dart already uses).
  final double? width;
  final bool docked;
  final List<Widget> children;

  /// Whether the frame casts its drop shadow. Off for a window whose colour
  /// is picked off the screen beside it (New Solid), so the shadow does not
  /// darken what the eyedropper reads.
  final bool shadow;

  final GlobalKey<WaveHostState>? wave;

  const DialogFrame(
      {super.key,
      this.width,
      required this.children,
      this.docked = false,
      this.shadow = true,
      this.wave});

  @override
  Widget build(BuildContext context) {
    final scope = ThemeScope.of(context);
    final t = scope.theme;
    if (docked) {
      return Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [Expanded(child: children.first), ...children.skip(1)],
      );
    }
    final column = Column(
      mainAxisSize: MainAxisSize.min,
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: children.length < 3 || children.any((c) => c is Flexible)
          ? children
          : [
              children.first,
              Flexible(
                child: SingleChildScrollView(
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.stretch,
                    children: children.sublist(1, children.length - 1),
                  ),
                ),
              ),
              children.last,
            ],
    );
    return SizedBox(
      width: width,
      child: dialogSurface(
        context,
        t,
        shadow: shadow,
        Entrance.content(
          spec: scope.motion.content,
          rise: scope.motion.contentRise,
          blur: scope.motion.contentBlur,
          child: wave == null
              ? column
              : WaveHost(
                  key: wave,
                  corner: t.m.part(context, 'dialog').radius ?? t.m.rLg,
                  ground: t.m.dialogBox(context).color ?? t.m.overlay,
                  child: column,
                ),
        ),
      ),
    );
  }
}

Widget dialogSurface(BuildContext context, LumitTheme t, Widget child,
    {bool shadow = true}) {
  final style = t.m.part(context, 'dialog');
  final radius = BorderRadius.circular(style.radius ?? t.m.rLg);
  return frosted(
    style,
    radius,
    Container(
      decoration: t.m.dialogBox(context, shadow: shadow, style: style),
      foregroundDecoration: style.edge(radius),
      child: ClipRRect(
        borderRadius: radius,
        child: StylePart(name: 'dialog', child: child),
      ),
    ),
  );
}

/// The title strip: what this dialog is, what it is about, and the way out.
///
/// [subject] is the thing being acted on — the composition's name in the
/// Export dialog — and it reads in the quiet colour beside the kicker, because
/// it is the user's word rather than the application's.
///
/// **The subject takes the whole of the space and the close mark is pushed to
/// the far end of it.** It is the one flexible child: a `Row` hands a second
/// one half the free space and does not give back what a short name leaves, so
/// the mark would drift inward.
///
/// A shape whose titles sit centred (Lantern) puts the name and the subject
/// in the middle of the strip with the header dot before them, and the close
/// mark stays in its corner.
///
/// [subjectWidget] stands where the subject's words would, for a window whose
/// subject can be changed from the strip: the Lottie and SVG window's
/// composition picker.
Widget dialogTitleBar(
  LumitTheme t, {
  required String title,
  String subject = '',
  Widget? subjectWidget,
  required VoidCallback onClose,
  required String keyPrefix,
}) {
  final hasSubject = subject.isNotEmpty || subjectWidget != null;
  final name = Row(
    mainAxisSize: MainAxisSize.min,
    children: [
      if (t.tokens.headerDot)
        Container(
          key: ValueKey<String>('$keyPrefix-title-dot'),
          width: 6,
          height: 6,
          margin: const EdgeInsetsDirectional.only(end: 6),
          decoration:
              BoxDecoration(color: t.m.accentLine, shape: BoxShape.circle),
        ),
      Flexible(
        child: Text(t.kickerCase(title),
            style: t.kickerOn, maxLines: 1, overflow: TextOverflow.ellipsis),
      ),
    ],
  );
  final about = Padding(
    padding: const EdgeInsetsDirectional.only(start: 10),
    child: subjectWidget ??
        MiddleEllipsis(subject, style: t.body.copyWith(color: t.textMuted)),
  );
  final close = LumitTooltip(
    message: l10n.close,
    child: HoverMark(
      swells: true,
      // From the glyph's own middle, which sits at the box's right.
      alignment: const Alignment(0.6, 0),
      builder: (context, lit) => GestureDetector(
        key: ValueKey<String>('$keyPrefix-close'),
        behavior: HitTestBehavior.opaque,
        onTap: onClose,
        child: SizedBox(
          // The mark is 12 wide at the drawing's inset; the extra 8 of
          // target hangs to its *left*, into the strip rather than into
          // the corner, so a comfortable click area costs the glyph no
          // part of the position the drawing gives it.
          width: dialogCloseGlyph + 8,
          height: dialogTitleStrip,
          child: Align(
            alignment: AlignmentDirectional.centerEnd,
            child: glyph.LumitIcon(
              LumitIcons.close,
              size: dialogCloseGlyph,
              colour: Color.lerp(t.textMuted, t.textPrimary, lit),
              semanticLabel: l10n.close,
            ),
          ),
        ),
      ),
    ),
  );
  final strip = Container(
    key: ValueKey<String>('$keyPrefix-title-strip'),
    height: dialogTitleStrip + 1,
    decoration: BoxDecoration(
      border: Border(bottom: BorderSide(color: t.hairline)),
    ),
    // 14 either side, as the drawing computes it: the mark's own inset from
    // the corner is the strip's, not a smaller one of its own.
    padding: const EdgeInsets.symmetric(horizontal: dialogPadding),
    child: t.tokens.titleCentred
        ? Stack(
            alignment: Alignment.center,
            children: [
              Row(
                mainAxisSize: MainAxisSize.min,
                children: [
                  name,
                  if (hasSubject) Flexible(child: about),
                ],
              ),
              Align(alignment: AlignmentDirectional.centerEnd, child: close),
            ],
          )
        : Row(
            children: [
              if (!hasSubject)
                Expanded(
                    child: Align(
                        alignment: AlignmentDirectional.centerStart,
                        child: name))
              else ...[
                name,
                Expanded(
                    child: Align(
                        alignment: AlignmentDirectional.centerStart,
                        child: about)),
              ],
              close,
            ],
          ),
  );
  return Builder(
    builder: (context) => GestureDetector(
      onSecondaryTapUp: (d) =>
          showWindowMenu(context, d.globalPosition, onClose: onClose),
      child: strip,
    ),
  );
}

Widget dialogTabs<T>(
  LumitTheme t, {
  required List<(T, String)> tabs,
  required T current,
  required ValueChanged<T> onPick,
  required String keyPrefix,
  Widget? trailing,
  Widget? Function(T page)? tabMark,
  bool focusable = false,
}) =>
    Container(
      key: ValueKey<String>('$keyPrefix-tabs'),
      height: dialogTabRow + 1,
      decoration: BoxDecoration(
        border: Border(bottom: BorderSide(color: t.hairline)),
      ),
      padding: const EdgeInsets.symmetric(horizontal: 10),
      child: SlideTray(
        chip: BoxDecoration(color: t.m.accentLine),
        child: Row(
          children: [
            for (final (page, label) in tabs)
              HoverMark(
                onPressed: focusable ? () => onPick(page) : null,
                builder: (context, lit) => GestureDetector(
                  key: ValueKey<String>('$keyPrefix-tab-$page'),
                  behavior: HitTestBehavior.opaque,
                  onTap: () => onPick(page),
                  child: Padding(
                    padding:
                        const EdgeInsetsDirectional.only(end: dialogTabGap),
                    child: Stack(
                      children: [
                        Container(
                          padding: const EdgeInsets.fromLTRB(6, 6, 6, 5),
                          decoration: BoxDecoration(
                            border: Border(
                              bottom: BorderSide(
                                // Clear when it is not the page in force, and
                                // a faint rule under the pointer: the rule is
                                // always there, so nothing shifts by a pixel
                                // as the tab changes (§7.1).
                                color: t.hairlineStrong.withValues(
                                    alpha: page == current
                                        ? 0
                                        : t.hairlineStrong.a * lit),
                              ),
                            ),
                          ),
                          child: Row(mainAxisSize: MainAxisSize.min, children: [
                            Text(
                              t.kickerCase(label),
                              style: page == current
                                  ? t.kickerOn
                                  : t.kicker.copyWith(
                                      color: Color.lerp(t.kicker.color,
                                          t.kickerOn.color, lit)),
                            ),
                            if (tabMark?.call(page) case final mark?) mark
                          ]),
                        ),
                        Positioned(
                          left: 0,
                          right: 0,
                          bottom: 0,
                          height: 1,
                          child: SlideTarget(
                              key:
                                  ValueKey<String>('$keyPrefix-tab-line-$page'),
                              active: page == current),
                        ),
                      ],
                    ),
                  ),
                ),
              ),
            if (trailing != null) ...[const Spacer(), trailing],
          ],
        ),
      ),
    );

/// A titled group: a washed box with its name on the top edge.
Widget dialogGroup(
  LumitTheme t,
  String title,
  List<Widget> rows, {
  Key? key,
}) =>
    Padding(
      key: key,
      padding: const EdgeInsets.only(top: 8),
      child: Stack(
        clipBehavior: Clip.none,
        children: [
          Container(
            decoration: BoxDecoration(
              color: t.m.wash,
              borderRadius: BorderRadius.circular(t.m.rMd),
            ),
            padding: const EdgeInsets.fromLTRB(13, 9, 13, 7),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.stretch,
              mainAxisSize: MainAxisSize.min,
              children: rows,
            ),
          ),
          PositionedDirectional(
            top: -6,
            start: 10,
            child: Container(
              padding: const EdgeInsets.symmetric(horizontal: 4),
              child: Text(t.kickerCase(title),
                  style: t.kicker.copyWith(color: t.textSecondary)),
            ),
          ),
        ],
      ),
    );

/// A section of a dialogue: a rule, its name, then its rows. The rule and the
/// name are one thing, so a dialogue is never fenced in twice.
Widget dialogSection(LumitTheme t, String title, List<Widget> rows) => Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      mainAxisSize: MainAxisSize.min,
      children: [
        Container(height: 1, color: t.hairline),
        Padding(
          padding:
              const EdgeInsets.fromLTRB(dialogPadding, 4, dialogPadding, 10),
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            mainAxisSize: MainAxisSize.min,
            children: [
              SizedBox(
                height: 24,
                child: Padding(
                  padding: const EdgeInsets.only(top: 8, bottom: 4),
                  child: Align(
                    alignment: AlignmentDirectional.centerStart,
                    child: Text(t.kickerCase(title), style: t.kicker),
                  ),
                ),
              ),
              ...rows,
            ],
          ),
        ),
      ],
    );

Widget _hoverIf(bool on, Widget child) => on ? HoverFill(child: child) : child;

/// A part of a long dialogue that folds away. Shut, it says what it holds in
/// [reading], so everything can be checked without opening anything. The twirl
/// hangs in the margin, which leaves the name on the edge the rows use.
Widget dialogFold(
  LumitTheme t, {
  required String title,
  required bool open,

  /// Null while the fold is held open, so the twirl does not pretend.
  required VoidCallback? onToggle,
  required List<Widget> rows,
  double? readingAt,
  String reading = '',
  bool dimmed = false,
  Key? key,
}) {
  final heading = Text(
    title,
    overflow: TextOverflow.ellipsis,
    style: t.body.copyWith(
        color: dimmed
            ? t.textDisabled
            : open
                ? t.textPrimary
                : null),
  );
  final value = Padding(
    padding: const EdgeInsetsDirectional.only(end: dialogPadding),
    child: Text(
      reading,
      maxLines: 1,
      overflow: TextOverflow.ellipsis,
      style: dialogMono(t),
    ),
  );
  return Column(
      key: key,
      crossAxisAlignment: CrossAxisAlignment.stretch,
      mainAxisSize: MainAxisSize.min,
      children: [
        Container(height: 1, color: t.hairline),
        // A fold held open does not light under the pointer: nothing would
        // happen on the click.
        _hoverIf(
          onToggle != null,
          GestureDetector(
            behavior: HitTestBehavior.opaque,
            onTap: onToggle,
            child: SizedBox(
              height: dialogFoldRow,
              child: Row(
                children: [
                  SizedBox(
                    width: dialogPadding,
                    child: Center(
                      child: TwirlTurn(
                        open: open,
                        child: glyph.LumitIcon(
                          open ? LumitIcons.collapse : LumitIcons.expand,
                          size: 12,
                          colour: t.textMuted,
                        ),
                      ),
                    ),
                  ),
                  if (readingAt == null)
                    Expanded(
                        child: Padding(
                            padding: const EdgeInsetsDirectional.only(end: 8),
                            child: heading))
                  else
                    SizedBox(width: readingAt, child: heading),
                  if (!open)
                    if (readingAt == null) value else Expanded(child: value),
                ],
              ),
            ),
          ),
        ),
        OpenReveal(
          open: open,
          child: Padding(
            padding:
                const EdgeInsets.fromLTRB(dialogPadding, 0, dialogPadding, 8),
            child: Inert(
              inert: dimmed,
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.stretch,
                mainAxisSize: MainAxisSize.min,
                children: rows,
              ),
            ),
          ),
        ),
      ],
    );
}

/// One row: its name on the left in a fixed column, its control beside it.
///
/// [labelColumn] and [gap] are the drawing's, and they differ between dialogs
/// — Export computes 100 and 10 in a 640px frame, New composition 110 and 12
/// in a 520px one. Neither is "the" dialog row; each drawing measures its own,
/// which is why this takes them rather than fixing one.
Widget dialogRow(
  LumitTheme t,
  String label,
  Widget control, {
  required double labelColumn,
  double gap = 10,
  double minHeight = 28,
  Key? key,
  bool dimmed = false,
}) =>
    ConstrainedBox(
      key: key,
      constraints: BoxConstraints(minHeight: minHeight),
      child: Row(
        children: [
          // One line, cut with the whole word on hover: a long German word
          // broke mid-letter onto a second line the row had no room for.
          SizedBox(
              width: labelColumn,
              child: FittedText(label,
                  dimmed ? t.body.copyWith(color: t.textDisabled) : t.body)),
          SizedBox(width: gap),
          Expanded(child: control),
        ],
      ),
    );

/// The footer: a factual line, then the actions, the filled one last.
///
/// The single filled action is the ceiling, not the floor — a dialog with
/// nothing to commit carries outlined buttons and no fill (§12A.4).
///
/// [stacked] drops the actions to a column, each at the footer's full width,
/// for a dialog too narrow to seat them in a line — §12A.6's ladder step 2. The
/// order is unchanged, so the filled action is still last, which in a column
/// means the bottom.
///
/// [leading] stands at the far edge in the line's place: an action kept
/// apart from the way out, such as one that ends something for everybody.
Widget dialogFooter(
  LumitTheme t, {
  String summary = '',
  Widget? leading,
  required List<Widget> actions,
  required String keyPrefix,
  bool stacked = false,
}) =>
    Container(
      key: ValueKey<String>('$keyPrefix-footer'),
      height: stacked ? null : dialogFooterHeight,
      decoration: BoxDecoration(
        border: Border(top: BorderSide(color: t.hairline)),
      ),
      padding: stacked
          ? const EdgeInsets.fromLTRB(
              dialogPadding, dialogFooterPad, dialogPadding, dialogFooterPad)
          : const EdgeInsets.symmetric(horizontal: dialogPadding),
      child: stacked
          ? Column(
              mainAxisSize: MainAxisSize.min,
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                if (summary.isNotEmpty)
                  Padding(
                    padding:
                        const EdgeInsets.only(bottom: dialogFooterStackGap),
                    child: Text(
                      summary,
                      key: ValueKey<String>('$keyPrefix-summary'),
                      style: dialogMono(t),
                      overflow: TextOverflow.ellipsis,
                    ),
                  ),
                for (final (index, action) in actions.indexed) ...[
                  if (index > 0) const SizedBox(height: dialogFooterStackGap),
                  SizedBox(height: dialogFooterButton, child: action),
                ],
              ],
            )
          : Row(
              children: [
                // The line takes all the room, which stands the actions at
                // the far end whatever its length.
                Expanded(
                  child: leading != null
                      ? Align(
                          alignment: AlignmentDirectional.centerStart,
                          child: SizedBox(
                              height: dialogFooterButton, child: leading),
                        )
                      : summary.isEmpty
                          ? const SizedBox.shrink()
                          : Text(
                              summary,
                              key: ValueKey<String>('$keyPrefix-summary'),
                              style: dialogMono(t),
                              overflow: TextOverflow.ellipsis,
                            ),
                ),
                for (final action in actions) ...[
                  const SizedBox(width: dialogFooterGap),
                  SizedBox(height: dialogFooterButton, child: action),
                ],
              ],
            ),
    );

/// The scrollbar Settings has, for a list long enough to be travelled by it:
/// a track down the side of [child], a thumb that drags, and a press on the
/// track that pages. [top] starts it lower, under something held over the
/// list.
///
/// The strip laid over the gutter is what takes the drag. A scrollbar's own
/// thumb answers a drag too, but one that starts anywhere else on the gutter
/// falls through to the window and carries it off.
Widget dialogGutter(
    BuildContext context, LumitTheme t, ScrollController controller,
    {double top = 0, required Widget child}) {
  const thickness = 6.0, inset = 2.0, ends = 8.0;
  return Stack(
    children: [
      RawScrollbar(
        controller: controller,
        thumbVisibility: true,
        trackVisibility: true,
        thickness: thickness,
        radius: const Radius.circular(ShapeTokens.stadium),
        thumbColor: t.m.inkAt(0.2),
        trackColor: t.m.inkAt(0),
        trackRadius: const Radius.circular(ShapeTokens.stadium),
        padding: EdgeInsetsDirectional.fromSTEB(0, top + ends, inset, ends),
        child: ScrollConfiguration(
          behavior: ScrollConfiguration.of(context).copyWith(scrollbars: false),
          child: child,
        ),
      ),
      PositionedDirectional(
        end: inset,
        top: top + ends,
        bottom: ends,
        width: thickness,
        child: GestureDetector(
          supportedDevices: dragDevices,
          behavior: HitTestBehavior.translucent,
          onVerticalDragUpdate: (drag) {
            if (!controller.hasClients) return;
            final position = controller.position;
            final viewport = position.viewportDimension;
            final range = position.maxScrollExtent;
            if (viewport <= 0 || range <= 0) return;
            // A pixel of gutter is worth as much of the list as a pixel of
            // thumb, so the thumb keeps up with the pointer.
            controller.jumpTo((position.pixels +
                    drag.delta.dy * (viewport + range) / viewport)
                .clamp(0.0, range));
          },
        ),
      ),
    ],
  );
}

/// A footer's filled action.
Widget dialogFilledAction(
  LumitTheme t, {
  required Key key,
  required String label,
  required VoidCallback? onPressed,
  bool autofocus = false,
}) =>
    HouseButton(
      key: key,
      primary: true,
      autofocus: autofocus,
      padding: const EdgeInsets.symmetric(horizontal: 16),
      onPressed: onPressed,
      child: Text(label),
    );

/// A footer's plain action.
Widget dialogPlainAction(
  LumitTheme t, {
  required Key key,
  required String label,
  required VoidCallback? onPressed,
}) =>
    HouseButton(
      key: key,
      padding: const EdgeInsets.symmetric(horizontal: 12),
      onPressed: onPressed,
      child: Text(label),
    );

/// A factual line — the footer's summary, a group's own reading. Mono, small,
/// quiet: it reports rather than labels.
TextStyle dialogMono(LumitTheme t) =>
    t.mono.copyWith(fontSize: dialogMonoSize, color: t.textMuted);

/// A thin thumb down the side of [child], which scrolls with [controller].
/// It is there for as long as there is more than fits, so a list that goes
/// on says so. It only shows where things are: a drag on a window moves the
/// window.
Widget dialogScroller(
        BuildContext context, LumitTheme t, ScrollController controller,
        {required Widget child}) =>
    RawScrollbar(
      controller: controller,
      thumbVisibility: true,
      interactive: false,
      thickness: 3,
      radius: const Radius.circular(ShapeTokens.stadium),
      thumbColor: t.m.inkAt(0.2),
      padding: const EdgeInsets.all(2),
      child: ScrollConfiguration(
        behavior: ScrollConfiguration.of(context).copyWith(scrollbars: false),
        child: child,
      ),
    );

Widget dialogDropdown<T>(
  LumitTheme t, {
  required String id,
  required T value,
  required List<T> options,
  required String Function(T) label,
  required ValueChanged<T>? onChanged,
  double? width,
  String? Function(T)? group,
  String? Function(T)? aside,
  String Function(T)? words,
  (List<T>, (T,)?) Function(List<String> terms)? find,
  Widget? Function(T)? mark,
  String? Function(T)? figure,
  Object? Function(T)? section,
  bool Function(T)? takes,
  String Function(T)? spoken,

  /// Why an option cannot be chosen: disabled, never hidden.
  String? Function(T)? disabledReason,
}) =>
    SizedBox(
      width: width,
      height: dialogControlHeight,
      child: BareDropdown<T>(
        key: ValueKey<String>(id),
        value: value,
        options: options,
        label: label,
        onChanged: onChanged,
        group: group,
        aside: aside,
        words: words,
        find: find,
        mark: mark,
        figure: figure,
        section: section,
        takes: takes,
        spoken: spoken,
        disabledReason: disabledReason,
      ),
    );

class FittedText extends StatelessWidget {
  final String text;
  final TextStyle style;

  final int lines;
  const FittedText(this.text, this.style, {super.key, this.lines = 1});

  @override
  Widget build(BuildContext context) => LayoutBuilder(
        builder: (context, box) {
          final line = Text(text,
              style: style, maxLines: lines, overflow: TextOverflow.ellipsis);
          final painter = TextPainter(
            text: TextSpan(text: text, style: style),
            maxLines: lines,
            textDirection: Directionality.of(context),
            textScaler: MediaQuery.textScalerOf(context),
          )..layout(maxWidth: box.maxWidth);
          final cut = painter.didExceedMaxLines;
          painter.dispose();
          // The tip wraps: a name of any length on one line would lie
          // across whatever is beside it.
          return cut
              ? LumitTooltip(message: text, maxWidth: 320, child: line)
              : line;
        },
      );
}

void takeTyping(BuildContext context) =>
    Provider.of<LumitState?>(context, listen: false)?.sendHeldTyping();

/// Enter presses a dialogue's default action wherever focus sits in it, and
/// Escape is the modal's. The window takes focus as it opens, so the keyboard
/// can say yes without having to find the button.
Widget dialogEnter({required VoidCallback? onEnter, required Widget child}) =>
    _LastFocus(
      onKeyEvent: (node, event) {
        if (event is! KeyDownEvent || onEnter == null) {
          return KeyEventResult.ignored;
        }
        if (event.logicalKey != LogicalKeyboardKey.enter &&
            event.logicalKey != LogicalKeyboardKey.numpadEnter) {
          return KeyEventResult.ignored;
        }
        takeTyping(node.context!);
        onEnter();
        return KeyEventResult.handled;
      },
      child: child,
    );

class _LastFocus extends StatefulWidget {
  const _LastFocus({required this.onKeyEvent, required this.child});

  final FocusOnKeyEventCallback onKeyEvent;
  final Widget child;

  @override
  State<_LastFocus> createState() => _LastFocusState();
}

class _LastFocusState extends State<_LastFocus> {
  final _node = FocusNode(debugLabel: 'dialog');

  @override
  void initState() {
    super.initState();
    WidgetsBinding.instance.addPostFrameCallback(
        (_) => scheduleMicrotask(_focusUnlessAFieldHas));
  }

  void _focusUnlessAFieldHas() {
    if (mounted) FocusScope.of(context).autofocus(_node);
  }

  @override
  void dispose() {
    _node.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) => Focus(
      focusNode: _node, onKeyEvent: widget.onKeyEvent, child: widget.child);
}

/// A short question with a button per answer, beside Cancel: the shape the
/// unsaved-changes window has. The last answer is the default, focused on
/// open. Cancel, Escape and the close mark answer null. [stacked] puts the
/// buttons in a column, for answers too long to sit in a row.
Future<T?> askLumitChoice<T>({
  required BuildContext context,
  required String title,
  String question = '',
  required List<(String, T)> answers,
  bool stacked = false,
  double width = 360,
}) =>
    showLumitModal<T>(
      context: context,
      builder: (close) => Builder(builder: (context) {
        final t = ThemeScope.of(context).theme;
        return DialogFrame(
          width: width,
          children: [
            dialogTitleBar(t,
                title: title, onClose: () => close(null), keyPrefix: 'choice'),
            if (question.isNotEmpty)
              Padding(
                padding: const EdgeInsets.all(dialogPadding),
                child: Text(question, style: t.body),
              ),
            dialogFooter(
              t,
              keyPrefix: 'choice',
              stacked: stacked,
              actions: [
                HouseButton(
                  key: const ValueKey('choice-cancel'),
                  onPressed: () => close(null),
                  child: Text(l10n.cancel),
                ),
                for (final (i, (label, value)) in answers.indexed)
                  HouseButton(
                    key: ValueKey('choice-$i'),
                    primary: i == answers.length - 1,
                    autofocus: i == answers.length - 1,
                    onPressed: () => close(value),
                    child: Text(label),
                  ),
              ],
            ),
          ],
        );
      }),
    );
