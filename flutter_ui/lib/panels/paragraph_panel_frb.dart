// The Paragraph panel: which side a text layer's lines line up on, and the
// room round them.
//
// Text is point text until it is given a box width, so each line the user
// breaks is a paragraph of its own. With a box the words wrap to it, and
// Justify stretches every line but a paragraph's last across it. A box height
// holds the block at one size, its lines at its top, middle or bottom.

import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/src/rust/api/assets.dart';
import 'package:lumit_flutter/src/rust/api/assets/style.dart';
import 'package:provider/provider.dart';

import '../icons/icons.dart';
import '../l10n/strings.dart';
import '../state/text_documents.dart';
import '../widgets/controls.dart';
import 'clip_artwork_binding.dart';
import 'text_target.dart';

class ParagraphPanelFrb extends StatefulWidget {
  const ParagraphPanelFrb({super.key, this.section, this.artwork});

  final Widget Function(List<Widget> rows)? section;
  final ClipArtworkBinding? artwork;

  @override
  State<ParagraphPanelFrb> createState() => _ParagraphPanelFrbState();
}

class _ParagraphPanelFrbState extends State<ParagraphPanelFrb>
    with TextTargetState<ParagraphPanelFrb> {
  @override
  ClipArtworkBinding? get clipArtwork => widget.artwork;

  @override
  Widget build(BuildContext context) {
    final ui = Provider.of<LumitUiState>(context, listen: false);
    return ListenableBuilder(
      listenable: Listenable.merge([ui.model, ui.selectedLayers, ui.tools]),
      builder: (context, _) {
        final t = ThemeScope.of(context).theme;
        final target = targetOf(ui);
        final paragraph = target.document.paragraph;
        final columns =
            paragraph.orientation == BridgeTextOrientation.vertical;
        final wraps =
            (columns ? paragraph.boxHeight : paragraph.boxWidth) != null;
        final held =
            (columns ? paragraph.boxWidth : paragraph.boxHeight) != null;

        var pad = const EdgeInsets.symmetric(horizontal: 4);

        Widget align(BridgeTextAlign side, LumitIcon icon, String tip) {
          final on = paragraph.align == side;
          return LumitTooltip(
            message: tip,
            child: HouseButton(
              key: ValueKey<String>('paragraph-align-${side.name}'),
              small: true,
              frameless: !on,
              active: on,
              padding: pad,
              onPressed: () => commitText(
                  ui, target, reflow((p) => p.copyWith(align: side))),
              child: lumitIcon(icon,
                  size: iconSize, color: on ? t.textPrimary : t.textMuted),
            ),
          );
        }

        Widget vertical(BridgeVerticalAlign side, LumitIcon icon, String tip) {
          final on = paragraph.vertical == side;
          return LumitTooltip(
            message: tip,
            child: HouseButton(
              key: ValueKey<String>('paragraph-vertical-${side.name}'),
              small: true,
              frameless: !on,
              active: on,
              padding: pad,
              onPressed: !held
                  ? null
                  : () => commitText(
                      ui, target, reflow((p) => p.copyWith(vertical: side))),
              child: lumitIcon(icon,
                  size: iconSize, color: on ? t.textPrimary : t.textMuted),
            ),
          );
        }

        Widget px(
          String keyName,
          double value,
          BridgeParagraphStyle Function(BridgeParagraphStyle, double) set, {
          double min = -8000,
          String? zeroLabel,
        }) =>
            SizedBox(
              width: valueCellWidth,
              child: DragValueField(
                key: ValueKey<String>(keyName),
                value: value,
                min: min,
                max: 8000,
                decimals: 1,
                suffix: ' px',
                zeroLabel: zeroLabel,
                resetTo: 0,
                stageLive: false,
                onChangeLive: (v) => previewText(
                    ui, target, reflow((p) => set(p, v.toDouble()))),
                onChangeEnd: (v) => commitText(
                    ui, target, reflow((p) => set(p, v.toDouble()))),
                onDragCancel: () => cancelTextPreview(ui, target),
                onChanged: (v) => commitText(
                    ui, target, reflow((p) => set(p, v.toDouble()))),
              ),
            );

        final flat = widget.section != null;
        return paragraphMenu(ui, target, textBody(t, widget.section,
            heading: target.name,
            children: [
              Padding(
                padding: EdgeInsets.fromLTRB(textInset(flat), 2, 10, 4),
                child: LayoutBuilder(builder: (context, box) {
                  final tight = box.maxWidth < 218;
                  pad = EdgeInsets.symmetric(horizontal: tight ? 2 : 4);
                  return Wrap(
                  spacing: tight ? 2 : 4,
                  children: [
                    align(BridgeTextAlign.left, LumitIcon.textAlignLeft,
                        l10n.tipParagraphAlignLeft),
                    align(BridgeTextAlign.centre, LumitIcon.textAlignCentre,
                        l10n.tipParagraphAlignCentre),
                    align(BridgeTextAlign.right, LumitIcon.textAlignRight,
                        l10n.tipParagraphAlignRight),
                    LumitTooltip(
                      message: l10n.tipParagraphJustify,
                      child: HouseButton(
                        key: const ValueKey<String>('paragraph-justify'),
                        small: true,
                        frameless: !paragraph.justify,
                        active: paragraph.justify,
                        padding: pad,
                        onPressed: !wraps
                            ? null
                            : () => commitText(
                                ui,
                                target,
                                reflow((p) =>
                                    p.copyWith(justify: !paragraph.justify))),
                        child: lumitToggle(LumitIcon.textJustify,
                            on: paragraph.justify,
                            size: iconSize,
                            color: paragraph.justify
                                ? t.textPrimary
                                : t.textMuted),
                      ),
                    ),
                    SizedBox(width: tight ? 6 : 8),
                    vertical(BridgeVerticalAlign.top, LumitIcon.textAlignTop,
                        l10n.tipParagraphAlignTop),
                    vertical(BridgeVerticalAlign.middle,
                        LumitIcon.textAlignMiddle,
                        l10n.tipParagraphAlignMiddle),
                    vertical(BridgeVerticalAlign.bottom,
                        LumitIcon.textAlignBottom,
                        l10n.tipParagraphAlignBottom),
                  ],
                );
                }),
              ),
              ...textRows(flat, [
                textCell(
                  t,
                  l10n.paragraphBoxWidth,
                  // Nought is no box, which is point text.
                  px('paragraph-box-width', paragraph.boxWidth ?? 0,
                      (p, v) => v > 0
                          ? p.copyWith(boxWidth: v)
                          : p.copyWith(noBox: true),
                      min: 0),
                ),
                textCell(
                  t,
                  l10n.paragraphBoxHeight,
                  // Nought is no height, which grows the block with its lines.
                  px('paragraph-box-height', paragraph.boxHeight ?? 0,
                      (p, v) => v > 0
                          ? p.copyWith(boxHeight: v)
                          : p.copyWith(autoHeight: true),
                      min: 0,
                      zeroLabel: l10n.paragraphBoxHeightAuto),
                ),
                if (wraps)
                  textCell(
                    t,
                    l10n.paragraphShrink,
                    HouseCheckbox(
                      key: const ValueKey('paragraph-shrink'),
                      value: paragraph.shrink,
                      onChanged: (on) => commitText(
                          ui, target, reflow((p) => p.copyWith(shrink: on))),
                    ),
                  ),
                textCell(
                  t,
                  l10n.paragraphIndentLeft,
                  px('paragraph-indent-left', paragraph.indentLeft,
                      (p, v) => p.copyWith(indentLeft: v)),
                ),
                textCell(
                  t,
                  l10n.paragraphIndentRight,
                  px('paragraph-indent-right', paragraph.indentRight,
                      (p, v) => p.copyWith(indentRight: v)),
                ),
                textCell(
                  t,
                  l10n.paragraphIndentFirst,
                  px('paragraph-indent-first', paragraph.indentFirst,
                      (p, v) => p.copyWith(indentFirst: v)),
                ),
                textCell(
                  t,
                  l10n.paragraphSpaceBefore,
                  px('paragraph-space-before', paragraph.spaceBefore,
                      (p, v) => p.copyWith(spaceBefore: v)),
                ),
                textCell(
                  t,
                  l10n.paragraphSpaceAfter,
                  px('paragraph-space-after', paragraph.spaceAfter,
                      (p, v) => p.copyWith(spaceAfter: v)),
                ),
              ]),
            ],
        ));
      },
    );
  }
}
