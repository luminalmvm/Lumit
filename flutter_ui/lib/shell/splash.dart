// The opening card: what covers the shell while a project is read in, or
// while any other job that takes seconds runs. The start-up splash is a
// window of its own (splash_window.dart).

import 'package:flutter/foundation.dart';
import 'package:flutter/widgets.dart';

import '../l10n/strings.dart';
import '../src/rust/api/state.dart' show OpenPhase;
import '../widgets/controls.dart';
import '../widgets/escape_ladder.dart';

/// The line the opening card shows for one phase of a project open.
///
/// The engine names the phase and Lumit says it in the reader's language — the
/// engine sends no English here, which is why there is nothing for
/// `engine_labels.dart` to carry.
String openPhaseLabel(OpenPhase phase) => switch (phase) {
      OpenPhase.readingFile => l10n.openingReadingFile,
      OpenPhase.readingPackedMedia => l10n.openingReadingPackedMedia,
      OpenPhase.resolvingMedia => l10n.openingResolvingMedia,
      OpenPhase.preparingProject => l10n.openingPreparingProject,
      OpenPhase.startingPreview => l10n.openingStartingPreview,
    };

/// The card shown while a document is being read off disk.
///
/// Its job is what it *hides*: opening a project replaces the whole document,
/// and the panels behind this are still drawing the previous one. Rather than
/// letting them empty out panel by panel as the new document arrives, the shell
/// leaves whatever was on screen standing and covers it with this until the new
/// project is adopted — one swap, no half-loaded interface.
///
/// The bar fills when the job can say how far it has got and sweeps when it
/// cannot. Opening a `.lum` can: the engine names each phase of the
/// read as it begins, and [fraction] is the share of the whole open behind it,
/// drawn as a percentage beside the phase's own line. A job that reports
/// nothing passes null and gets the sweep, which claims nothing.
///
/// **A card keeps whichever bar it opened with.** The two are not swapped
/// mid-life — a sweep that turned into a fill a moment after appearing would
/// read as a stumble — so a caller that will report progress reports it from
/// the first frame.
///
/// [label] names what is being waited for. It defaults to opening a project,
/// which is what the card was built for; a job that takes the same seconds and
/// wants the same "hands off, this is working" reads its own line instead — see
/// [BusyOverlay].
class OpeningOverlay extends StatefulWidget {
  final String? label;

  /// How far the job has got, 0..1, or null for one that cannot say.
  final double? fraction;

  final VoidCallback? onCancel;

  final String? cancelLabel;

  const OpeningOverlay(
      {super.key, this.label, this.fraction, this.onCancel, this.cancelLabel});

  @override
  State<OpeningOverlay> createState() => _OpeningOverlayState();
}

class _OpeningOverlayState extends State<OpeningOverlay> {
  VoidCallback? _escapeRelease;

  @override
  void initState() {
    super.initState();
    // The card has the window, so Escape is its own: it presses Cancel where
    // there is one, and reaches nothing underneath either way.
    _escapeRelease = EscapeLadder.register(EscapeRung.dialog, () {
      widget.onCancel?.call();
      return true;
    });
  }

  @override
  void dispose() {
    _escapeRelease?.call();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    // Nothing underneath is clickable while the document it belongs to is being
    // replaced, and the scrim is what says so. The card rises rather than
    // cutting in, and the scrim takes every click meant for the shell from the
    // first frame either way. Absorbing is lifted only for the card's own
    // Cancel.
    return AbsorbPointer(
      absorbing: widget.onCancel == null,
      child: Stack(fit: StackFit.expand, children: [
        Entrance.scrim(
          spec: ThemeScope.of(context).motion.scrim,
          child: ColoredBox(color: t.scrim),
        ),
        Center(
          child: Entrance(
            spec: ThemeScope.of(context).motion.swap,
            rise: ThemeScope.of(context).motion.revealRise,
            child: ProgressCard(
              label: widget.label ?? l10n.openingProject,
              fraction: widget.fraction,
              footer: widget.onCancel == null
                  ? null
                  : Align(
                      alignment: AlignmentDirectional.centerEnd,
                      child: HouseButton(
                        key: const ValueKey('busy-cancel'),
                        padding: const EdgeInsets.symmetric(horizontal: 12),
                        onPressed: widget.onCancel,
                        child: Text(widget.cancelLabel ?? l10n.cancel),
                      ),
                    ),
            ),
          ),
        ),
      ]),
    );
  }
}

/// The opening card over the shell for any other job that takes seconds.
///
/// A job the interface must not be used during — beat detection is the first —
/// puts its line into [busy] while it runs and clears it after, and this shows
/// the same card the rest of the time it shows nothing.
///
/// [progress] is the fraction the job reports, where it reports one: beat
/// detection does, and its bar fills and says the percentage exactly as an open
/// does. A job with nothing to report leaves this out and keeps the sweep,
/// which claims nothing about work it cannot see.
///
/// [cancel] is how the job is stopped, where it can be: packing a project can,
/// and its card carries a Cancel button. It is read when the card goes up, and
/// so is [cancelLabel], which is what the button says.
class BusyOverlay extends StatelessWidget {
  final ValueListenable<String?> busy;
  final ValueListenable<double?>? progress;
  final ValueListenable<VoidCallback?>? cancel;
  final ValueListenable<String?>? cancelLabel;

  const BusyOverlay(
      {super.key,
      required this.busy,
      this.progress,
      this.cancel,
      this.cancelLabel});

  @override
  Widget build(BuildContext context) => ValueListenableBuilder<String?>(
        valueListenable: busy,
        builder: (context, label, _) {
          if (label == null) return const SizedBox.shrink();
          final reported = progress;
          final onCancel = cancel?.value;
          final says = cancelLabel?.value;
          if (reported == null) {
            return OpeningOverlay(
                label: label, onCancel: onCancel, cancelLabel: says);
          }
          return ValueListenableBuilder<double?>(
            valueListenable: reported,
            builder: (context, fraction, _) => OpeningOverlay(
                label: label,
                fraction: fraction,
                onCancel: onCancel,
                cancelLabel: says),
          );
        },
      );
}

/// Run [job] with the card up, labelled [label], and take it down when the job
/// settles either way.
///
/// The card comes down on a failure as much as on a success: a job that ends in
/// nothing — no audio to find beats in — must not leave the shell covered.
Future<void> showBusyWhile(
  ValueNotifier<String?> busy,
  String label,
  Future<void> job,
) {
  busy.value = label;
  return job.whenComplete(() => busy.value = null);
}

class ProgressCard extends StatefulWidget {
  const ProgressCard({
    super.key,
    required this.label,
    required this.fraction,
    this.detail,
    this.footer,
  });

  final String label;
  final double? fraction;
  final Widget? detail;
  final Widget? footer;

  @override
  State<ProgressCard> createState() => _ProgressCardState();
}

class _ProgressCardState extends State<ProgressCard>
    with SingleTickerProviderStateMixin {
  /// Only ever built for the indeterminate card: a controller left repeating
  /// under a bar that is being told its own fill would keep the tree from ever
  /// settling, for an animation nothing draws. And only at Full, since it is a
  /// loop: below that the bar stands full and still.
  AnimationController? _sweep;

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    _syncSweep();
  }

  @override
  void didUpdateWidget(covariant ProgressCard oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (oldWidget.fraction != widget.fraction) _syncSweep();
  }

  void _syncSweep() {
    if (widget.fraction == null && loops(context)) {
      final sweep = _sweep ??= AnimationController(
        vsync: this,
        duration: const Duration(milliseconds: 900),
      );
      if (!sweep.isAnimating) sweep.repeat();
    } else {
      _sweep?.stop();
    }
  }

  @override
  void dispose() {
    _sweep?.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    return Container(
      width: 260,
      padding: const EdgeInsets.all(20),
      decoration: t.m.dialogBox(context),
      child: Column(
        mainAxisSize: MainAxisSize.min,
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Row(children: [
            Expanded(child: Text(widget.label, style: t.bodyPrimary)),
            if (widget.fraction case final value?) ...[
              const SizedBox(width: 6),
              Text(l10n.openingPercent((value.clamp(0.0, 1.0) * 100).round()),
                  style: t.small),
            ],
          ]),
          if (widget.detail case final body?) ...[
            const SizedBox(height: 4),
            body,
          ],
          const SizedBox(height: 12),
          if (_sweep case final animation? when animation.isAnimating)
            AnimatedBuilder(
              animation: animation,
              builder: (context, _) => HouseProgressBar(
                  fraction: animation.value, eased: false),
            )
          else if (widget.fraction == null)
            const Opacity(
              opacity: 0.5,
              child: HouseProgressBar(fraction: 1, eased: false),
            )
          else
            HouseProgressBar(fraction: widget.fraction ?? 0),
          if (widget.footer case final actions?) ...[
            const SizedBox(height: 14),
            actions,
          ],
        ],
      ),
    );
  }
}
