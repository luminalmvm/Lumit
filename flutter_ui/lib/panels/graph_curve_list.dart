
import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';

import '../icons/lumit_icon.dart' as glyph;
import '../icons/lumit_icons.dart';
import '../theme/theme.dart';
import '../widgets/controls.dart';
import 'graph_channels.dart';

const double _listWidth = 280;
const double _rowHeight = 16;

const double _foldHeight = 12;

/// Whether the list is folded away. For the session and every graph, so a
/// list put away stays away as the selection changes.
final ValueNotifier<bool> curveListFolded = ValueNotifier(false);

const double _nameWidth = 96;

const double _fadedOpacity = 0.2;
const double _fadedGrey = 0.6;

Widget _name(bool alone, Widget text) =>
    alone ? Flexible(child: text) : SizedBox(width: _nameWidth, child: text);

class GraphCurveList extends StatefulWidget {
  final List<GraphChannel> channels;

  /// Whether [channel] is drawn dashed: on show without being picked.
  final bool Function(GraphChannel channel) dashed;
  final String? lit;
  final ValueChanged<String?> onHover;
  final ValueChanged<GraphChannel> onToggle;
  final ValueChanged<GraphChannel> onSolo;
  final void Function(GraphChannel channel, Offset at) onMenu;
  final double maxHeight;

  final bool clear;

  final ValueListenable<bool> near;

  const GraphCurveList({
    super.key,
    required this.channels,
    required this.dashed,
    required this.lit,
    required this.onHover,
    required this.onToggle,
    required this.onSolo,
    required this.onMenu,
    required this.maxHeight,
    required this.near,
    this.clear = false,
  });

  @override
  State<GraphCurveList> createState() => _GraphCurveListState();
}

class _GraphCurveListState extends State<GraphCurveList> {
  bool _over = false;

  @override
  Widget build(BuildContext context) {
    final motion = ThemeScope.of(context).motion;
    return ListenableBuilder(
      listenable: Listenable.merge([curveListFolded, widget.near]),
      builder: (context, _) {
        final faded = widget.clear || (widget.near.value && !_over);
        final spec = faded ? motion.hoverIn : motion.hoverOut;
        return IgnorePointer(
          ignoring: widget.clear,
          child: MouseRegion(
            onEnter: (_) => setState(() => _over = true),
            onExit: (_) => setState(() => _over = false),
            child: AnimatedOpacity(
              opacity: faded ? _fadedOpacity : 1,
              duration: spec.duration,
              curve: spec.curve,
              child: _list(context, curveListFolded.value, faded),
            ),
          ),
        );
      },
    );
  }

  Color _stroke(LumitTheme t, GraphChannel c, bool faded) {
    final colour = t.curve[c.colourIndex % t.curve.length];
    return faded ? Color.lerp(colour, t.textMuted, _fadedGrey)! : colour;
  }

  Widget _list(BuildContext context, bool folded, bool faded) {
    final channels = widget.channels;
    final t = ThemeScope.of(context).theme;
    final hidden = hiddenCurves.value;
    // What differs comes first, so a long layer name can't push every row's
    // property off the end. One layer has no need to say its name at all.
    final oneLayer = {
          for (final c in channels) c.entry.layer.internallayerId,
        }.length ==
        1;

    return ConstrainedBox(
      constraints: BoxConstraints(maxWidth: _listWidth, maxHeight: widget.maxHeight),
      child: DecoratedBox(
        decoration: BoxDecoration(
          color: t.surface0.withValues(alpha: 0.85),
          borderRadius: BorderRadius.circular(t.tokens.controlRadius),
        ),
        child: SingleChildScrollView(
          padding: const EdgeInsets.symmetric(vertical: 2),
          child: IntrinsicWidth(
            child: Column(
              mainAxisSize: MainAxisSize.min,
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                _fold(t, folded, hidden, faded),
                if (!folded)
                  for (final c in channels)
                    _row(t, c, oneLayer, hidden.contains(c.id), faded),
              ],
            ),
          ),
        ),
      ),
    );
  }

  Widget _fold(LumitTheme t, bool folded, Set<String> hidden, bool faded) =>
      HoverMark(
        builder: (context, lit) => GestureDetector(
          key: const ValueKey<String>('graph-curve-list-fold'),
          behavior: HitTestBehavior.opaque,
          onTap: () => curveListFolded.value = !folded,
          child: SizedBox(
            height: _foldHeight,
            child: Padding(
              padding: const EdgeInsets.symmetric(horizontal: 6),
              child: Row(
                mainAxisSize: MainAxisSize.min,
                children: [
                  TwirlTurn(
                    open: !folded,
                    child: glyph.LumitIcon(
                      folded ? LumitIcons.expand : LumitIcons.collapse,
                      size: 8,
                      colour: Color.lerp(t.textMuted, t.textPrimary, lit)!,
                    ),
                  ),
                  if (folded)
                    for (final c in widget.channels) ...[
                      const SizedBox(width: 4),
                      Container(
                        width: 8,
                        height: hidden.contains(c.id) ? 1 : 2,
                        color: hidden.contains(c.id)
                            ? t.hairlineStrong
                            : _stroke(t, c, faded),
                      ),
                    ],
                ],
              ),
            ),
          ),
        ),
      );

  Widget _row(
      LumitTheme t, GraphChannel c, bool oneLayer, bool off, bool faded) {
    final colour = _stroke(t, c, faded);
    final lead = '${c.entry.info.name} · ';
    final name =
        c.label.startsWith(lead) ? c.label.substring(lead.length) : c.label;
    final bright = widget.lit == c.id;
    return MouseRegion(
      onEnter: (_) => widget.onHover(c.id),
      onExit: (_) => widget.onHover(null),
      child: GestureDetector(
        key: ValueKey<String>('graph-curve-${c.id}'),
        behavior: HitTestBehavior.opaque,
        onTap: () => HardwareKeyboard.instance.isAltPressed
            ? widget.onSolo(c)
            : widget.onToggle(c),
        onSecondaryTapDown: (d) => widget.onMenu(c, d.globalPosition),
        child: SizedBox(
          height: _rowHeight,
          child: Padding(
            padding: const EdgeInsets.symmetric(horizontal: 6),
            child: Row(
              children: [
                Container(
                  width: 10,
                  height: off ? 1 : 2,
                  color: off ? t.hairlineStrong : colour,
                ),
                const SizedBox(width: 6),
                _name(
                    oneLayer,
                    Text(
                      name,
                      maxLines: 1,
                      overflow: TextOverflow.ellipsis,
                      style: t.small.copyWith(
                        color: off
                            ? t.textDisabled
                            : bright
                                ? t.textPrimary
                                : widget.dashed(c)
                                    ? t.textMuted
                                    : t.textSecondary,
                      ),
                    )),
                if (!oneLayer) ...[
                  const SizedBox(width: 8),
                  Expanded(
                    child: Text(
                      c.entry.info.name,
                      maxLines: 1,
                      overflow: TextOverflow.ellipsis,
                      style: t.small
                          .copyWith(color: off ? t.textDisabled : t.textMuted),
                    ),
                  ),
                ],
              ],
            ),
          ),
        ),
      ),
    );
  }
}
