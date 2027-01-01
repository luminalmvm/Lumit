import 'dart:math' as math;

import 'package:flutter/widgets.dart';

import '../icons/lumit_icon.dart';
import '../icons/lumit_icons.dart';
import '../l10n/strings.dart';
import '../theme/theme.dart';
import '../widgets/box_scroll.dart';
import '../widgets/controls.dart';
import 'export_dialog_frb.dart' show ExportExtra, exportExtras;
import 'settings_rows.dart';

const double _rowsShown = 4.7;
const double _inset = 7;

class CodecBox extends StatefulWidget {
  final String? wanted;
  final Widget Function(ExportExtra codec) row;

  const CodecBox({super.key, this.wanted, required this.row});

  @override
  State<CodecBox> createState() => _CodecBoxState();
}

class _CodecBoxState extends State<CodecBox> {
  final _scroll = ScrollController();
  final _wanted = GlobalKey();

  @override
  void initState() {
    super.initState();
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (_wanted.currentContext?.findRenderObject() case final row?) {
        _scroll.position.ensureVisible(row, alignment: 0.5);
      }
    });
  }

  @override
  void dispose() {
    _scroll.dispose();
    super.dispose();
  }

  void _uncover(BuildContext row) {
    final box = row.findRenderObject()! as RenderBox;
    box.showOnScreen(
        rect: (Offset.zero & box.size).inflate(settingsRowHeight / 2));
  }

  @override
  Widget build(BuildContext context) => FocusTraversalGroup(
        child: SizedBox(
          key: const ValueKey('settings-codecs'),
          height: _inset + _rowsShown * settingsRowHeight,
          child: BoxScroll(
            controller: _scroll,
            child: SingleChildScrollView(
              key: const ValueKey('settings-codecs-list'),
              controller: _scroll,
              physics: const ClampingScrollPhysics(),
              padding: const EdgeInsets.all(_inset),
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: [
                  for (final codec in exportExtras)
                    Builder(
                      key: codec.name == widget.wanted ? _wanted : null,
                      builder: (context) => Focus(
                        canRequestFocus: false,
                        skipTraversal: true,
                        onFocusChange: (inside) {
                          if (inside) _uncover(context);
                        },
                        child: widget.row(codec),
                      ),
                    ),
                ],
              ),
            ),
          ),
        ),
      );
}

class CodecRow extends StatelessWidget {
  final ExportExtra codec;
  final bool added;
  final ValueChanged<bool> onChanged;

  const CodecRow({
    super.key,
    required this.codec,
    required this.added,
    required this.onChanged,
  });

  HouseButton _button(LumitTheme t, {required bool adds}) => HouseButton(
        key: ValueKey<String>('settings-codec-${codec.codec}'),
        small: true,
        frameless: !adds,
        onPressed: () => onChanged(adds),
        child: Text(adds ? l10n.settingsCodecAdd : l10n.settingsAddonsRemove,
            style: t.small),
      );

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    final muted = t.body.copyWith(color: t.textMuted);
    return HoverFill(
      radius: BorderRadius.circular(t.m.rSm),
      child: Container(
        height: settingsRowHeight,
        padding: const EdgeInsetsDirectional.symmetric(horizontal: 10),
        child: Row(children: [
          Expanded(
            flex: 3,
            child: Row(children: [
              Flexible(
                child: Text(codec.name,
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                    style: t.bodyPrimary.copyWith(fontWeight: FontWeight.w500)),
              ),
              if (added) ...[
                const SizedBox(width: 7),
                const ExcludeSemantics(child: DoneMark(plain: true)),
              ],
            ]),
          ),
          const SizedBox(width: 12),
          Expanded(
            flex: 2,
            child: Text(codec.containers,
                maxLines: 1, overflow: TextOverflow.ellipsis, style: muted),
          ),
          SizedBox(
            width: 12,
            child: codec.alpha
                ? Semantics(
                    label: l10n.exportCodecKeepsTransparency,
                    child: LumitIcon(LumitIcons.transparency,
                        size: 12, colour: t.textMuted),
                  )
                : null,
          ),
          const SizedBox(width: 12),
          Container(
            width: math.max(
                houseButtonWidth(context, _button(t, adds: true)),
                houseButtonWidth(context, _button(t, adds: false))),
            alignment: AlignmentDirectional.centerEnd,
            child: Semantics(
                label: codec.name, child: _button(t, adds: !added)),
          ),
        ]),
      ),
    );
  }
}
