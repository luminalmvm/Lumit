// What the Text and Paragraph panels edit, and how an edit reaches it.
//
// With text layers selected the panels edit those layers. With none selected
// they edit what the Type tool sets new text in, which is how After Effects'
// Character panel works too.
//
// A value being dragged is shown through the text preview path, the same one
// typing uses, and the document is written once when the drag ends. One drag
// is then one undo step, and several selected layers are one step too.

import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/src/rust/api/assets.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:provider/provider.dart';

import '../l10n/strings.dart';
import '../shell/menu_bar_frb.dart' show MenuEntry, menuEntriesFlyout;
import '../state/staged_edit.dart';
import '../state/text_documents.dart';
import '../state/tools.dart';
import '../theme/theme.dart';
import '../widgets/controls.dart';
import 'fx_section.dart'
    show fxKeyColumnWidth, fxRowHeight, fxTwoColumnRow;
import 'text_animation_presets.dart' show textPresetRows;
import 'timeline_extras_frb.dart' show showMenuAt;

typedef TextChange = BridgeTextDocument Function(BridgeTextDocument document);

class TextTarget {
  /// The selected text layers, top first. Empty when the panel is editing
  /// what new text is set in.
  final List<LayerReference> layers;

  final String? name;

  /// The document the controls show: the first layer's, or one made of the
  /// Type tool's options. While a value is being dragged it is the document
  /// the drag has reached, so the number under the pointer moves.
  final BridgeTextDocument document;

  final BridgeTextDocument held;

  const TextTarget({
    required this.layers,
    required this.name,
    required this.document,
    required this.held,
  });
}

mixin TextTargetState<T extends StatefulWidget> on State<T> {
  final StagedEdit _tick = StagedEdit();

  static BridgeTextStyle? _copiedStyle;
  static BridgeParagraphStyle? _copiedParagraph;

  Widget styleMenu(LumitUiState ui, TextTarget target, Widget child) =>
      textPanelMenu(
        context,
        animate: textPresetRows(
            Provider.of<LumitState>(context, listen: false), ui),
        onCopy: () => _copiedStyle = target.document.style,
        onPaste: _copiedStyle == null
            ? null
            : () => commitText(
                ui, target, restyle((_) => _copiedStyle!)),
        onReset: () => commitText(
            ui,
            target,
            (document) => document.copyWith(
                size: plainTextSize,
                fill: const BridgeColourRgba(r: 1, g: 1, b: 1, a: 1),
                style:
                    plainTextStyle.copyWith(kerning: BridgeKerning.metrics))),
        child: child,
      );

  Widget paragraphMenu(LumitUiState ui, TextTarget target, Widget child) =>
      textPanelMenu(
        context,
        onCopy: () => _copiedParagraph = target.document.paragraph,
        onPaste: _copiedParagraph == null
            ? null
            : () => commitText(
                ui,
                target,
                reflow((p) =>
                    _copiedParagraph!.copyWith(orientation: p.orientation))),
        onReset: () => commitText(
            ui,
            target,
            reflow((p) =>
                plainParagraphStyle.copyWith(orientation: p.orientation))),
        child: child,
      );

  BridgeTextDocument? _staged;

  @override
  void dispose() {
    _tick.cancel();
    super.dispose();
  }

  TextTarget targetOf(LumitUiState ui) {
    final selected = ui.selectedLayerIds;
    final layers = <LayerReference>[];
    String? name;
    BridgeTextDocument? document;
    for (final entry in ui.model.heldLayers) {
      if (entry.info.kind != BridgeLayerKind.text) continue;
      if (!selected.contains(entry.layer.internallayerId)) continue;
      try {
        // The first one's document is the one shown, and the only one read:
        // this runs on every build, and a drag with thirty layers selected
        // was thirty reads across the bridge for each move of the pointer.
        if (document == null) {
          final read = entry.layer.getText();
          if (read == null) continue;
          document = read;
        }
        name ??= entry.info.name;
        layers.add(entry.layer);
      } catch (_) {
      }
    }
    final held = document ?? _newText(ui.tools);
    return TextTarget(
      layers: layers,
      name: name,
      document: _staged ?? held,
      held: held,
    );
  }

  BridgeTextDocument _newText(ToolsState tools) => BridgeTextDocument(
        text: '',
        size: tools.textSize,
        fill: tools.paintOf(ToolGroup.type).fill.rgba,
        pathOffset: const BridgeScalar.static_(0),
        animators: const [],
        style: tools.textStyle,
        paragraph: tools.paragraphStyle,
      );

  /// Show [change] on the picture without writing it. Only the first selected
  /// layer is previewed, the rest follow when the drag ends.
  void previewText(LumitUiState ui, TextTarget target, TextChange change) {
    final document = change(target.held);
    setState(() => _staged = document);
    final comp = ui.selectedComp;
    if (target.layers.isEmpty || comp == null) return;
    final layer = target.layers.first;
    ui.liveText.value = {layer.internallayerId: document};
    _tick.tick(Provider.of<LumitState>(context, listen: false).project,
        () => _write(target, change));
  }

  void cancelTextPreview(LumitUiState ui, TextTarget target) {
    _tick.cancel();
    setState(() => _staged = null);
    if (ui.liveText.value.isNotEmpty) ui.liveText.value = const {};
  }

  void _write(TextTarget target, TextChange change) {
    for (final layer in target.layers) {
      try {
        final current = layer.getText();
        if (current != null) layer.setText(document: change(current));
      } catch (_) {
        // A layer that went mid-gesture keeps nothing of it.
      }
    }
  }

  /// Write [change] to every selected text layer as one undo step, or to the
  /// Type tool's options when none is selected.
  void commitText(LumitUiState ui, TextTarget target, TextChange change) {
    if (_staged != null) setState(() => _staged = null);
    if (ui.liveText.value.isNotEmpty) ui.liveText.value = const {};
    if (target.layers.isEmpty) {
      final next = change(target.held);
      ui.tools
        ..textSize = next.size
        ..setPaint(ToolGroup.type,
            fill: ToolColour(next.fill.r, next.fill.g, next.fill.b))
        ..textStyle = next.style
        ..paragraphStyle = next.paragraph;
      _tick.cancel();
      return;
    }
    final project = Provider.of<LumitState>(context, listen: false).project;
    final group = target.layers.length > 1 && project != null;
    if (group) project.beginUndoGroup();
    try {
      _write(target, change);
    } finally {
      if (group) project.endUndoGroup();
      _tick.cancel();
    }
    ui.model.refresh();
  }
}

TextChange restyle(BridgeTextStyle Function(BridgeTextStyle style) change) =>
    (document) => document.copyWith(style: change(document.style));

TextChange reflow(
        BridgeParagraphStyle Function(BridgeParagraphStyle paragraph) change) =>
    (document) => document.copyWith(paragraph: change(document.paragraph));

/// The heading both panels open with when a layer is being edited: its name.
/// With none selected they edit what new text will be set in, and there is
/// nothing to name, so only the gap is left.
Widget textTargetHeading(LumitTheme t, String? label) => Padding(
      padding: EdgeInsets.fromLTRB(10, 8, 10, label == null ? 0 : 4),
      child: label == null
          ? null
          : Text(
              label,
              style: t.bodyPrimary,
              maxLines: 1,
              overflow: TextOverflow.ellipsis,
            ),
    );

Widget textPanelMenu(
  BuildContext context, {
  required VoidCallback onCopy,
  required VoidCallback? onPaste,
  required VoidCallback onReset,
  required Widget child,
  List<MenuEntry>? animate,
}) =>
    GestureDetector(
      behavior: HitTestBehavior.opaque,
      onSecondaryTapDown: (d) => showMenuAt<void>(
        context: context,
        position: d.globalPosition,
        rows: (close) {
          void run(VoidCallback? act) {
            close(null);
            act?.call();
          }

          return [
            MenuRow(
              key: const ValueKey('text-menu-reset'),
              onPressed: () => run(onReset),
              child: Text(l10n.reset),
            ),
            const MenuDivider(),
            MenuRow(
              key: const ValueKey('text-menu-copy-style'),
              onPressed: () => run(onCopy),
              child: Text(l10n.textCopyStyle),
            ),
            MenuRow(
              key: const ValueKey('text-menu-paste-style'),
              enabled: onPaste != null,
              onPressed: () => run(onPaste),
              child: MenuLabel(l10n.textPasteStyle, enabled: onPaste != null),
            ),
            if (animate != null) ...[
              const MenuDivider(),
              SubmenuRow(
                key: const ValueKey('text-menu-animate'),
                closeParent: () => close(null),
                submenu: (dismiss) => menuEntriesFlyout(animate, dismiss),
                child: Text(l10n.menuAnimateText),
              ),
            ],
          ];
        },
      ),
      child: child,
    );

class TextRows extends InheritedWidget {
  const TextRows({super.key, required super.child});

  @override
  bool updateShouldNotify(TextRows oldWidget) => false;
}

List<Widget> textRows(bool flat, List<Widget> cells) =>
    flat ? cells : [textGrid(cells)];

double textInset(bool flat) => flat ? fxKeyColumnWidth + 4 : 10;

double textRowHeight(LumitTheme t, bool flat) =>
    flat ? fxRowHeight(t) : t.density.propertyRow;

Widget textBody(LumitTheme t, Widget Function(List<Widget> rows)? section,
        {required String? heading, required List<Widget> children}) =>
    section == null
        ? Container(
            color: t.surface0,
            child: ListView(
                children: [textTargetHeading(t, heading), ...children]))
        : TextRows(child: section(children));

Widget textCell(LumitTheme t, String label, Widget control) => Builder(
      builder: (context) =>
          context.getInheritedWidgetOfExactType<TextRows>() == null
              ? _textCell(t, label, control)
              : fxTwoColumnRow(
                  context: context,
                  name: Text(t.propertyCase(label),
                      style: t.body,
                      maxLines: 1,
                      overflow: TextOverflow.ellipsis),
                  control: control),
    );

Widget _textCell(LumitTheme t, String label, Widget control) => SizedBox(
      height: t.density.propertyRow,
      child: Row(
        children: [
          const SizedBox(width: 10),
          SizedBox(
            width: 92,
            child: Text(
              label,
              style: t.body.copyWith(color: t.textMuted),
              maxLines: 1,
              overflow: TextOverflow.ellipsis,
            ),
          ),
          Expanded(child: Align(alignment: AlignmentDirectional.centerStart, child: control)),
          const SizedBox(width: 10),
        ],
      ),
    );

/// How wide a column of cells gets. Past this a value is only further from its
/// label.
const double _textColumn = 210;

Widget textGrid(List<Widget> cells) => LayoutBuilder(
      builder: (context, constraints) {
        final columns = constraints.maxWidth >= 2 * _textColumn ? 2 : 1;
        final width = columns == 2
            ? _textColumn
            : constraints.maxWidth.clamp(0.0, _textColumn * 1.4);
        return Align(
          alignment: AlignmentDirectional.topStart,
          child: SizedBox(
            width: columns * width,
            child: Wrap(
              children: [
                for (final cell in cells) SizedBox(width: width, child: cell)
              ],
            ),
          ),
        );
      },
    );
