// The shader editor: the window `Edit shader…` opens on a Custom shader
// (docs/impl/custom-shader.md §3.2, CS3).
//
// **In plain terms.** A Custom shader holds a small program the user wrote, and
// this is where they write it. A monospaced box with numbered lines, a line
// under it saying whether the program compiles — and if it does not, the
// compiler's own sentence with the line number moved onto the text they are
// looking at — and two buttons: put it on the effect, or leave it alone.
//
// **Nothing here decides anything.** The text is compiled by the engine
// (`shader_status`), the rows it declares are grown by the engine, and Apply is
// one `setShaderSource` staged on the handle and committed with the stack —
// which makes an edit one `SetLayerEffects` and one undo step, the shape every
// other stack edit has. The window is a place to type.
//
// **Typing does not compile.** Apply compiles, and a short pause in the typing
// asks the engine what it thinks of the text so far — the answer is cached by
// source hash on the engine side, so asking twice about the same text costs
// nothing, and the question is never asked from a rebuild.

import '../state/os_keys.dart';
import 'dart:async';
import 'dart:io' show File;

import 'package:flutter/rendering.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter/services.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/panels/effect_param_row_frb.dart';
import 'package:provider/provider.dart';
import 'package:uuid/uuid.dart';

import 'package:lumit_flutter/src/rust/api/comp_graph.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/graph.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/src/rust/api/project.dart' show ProjectReference;

import '../l10n/strings.dart';
import '../shell/dialog_frame.dart';
import '../shell/expression_dialog_frb.dart';
import '../state/file_dialogs.dart';
import '../state/staged_edit.dart';
import '../theme/theme.dart';
import '../widgets/controls.dart';

const double shaderEditorWidth = 640;
const double shaderEditorWellHeight = 320;

/// The window's own height when it first opens: the well above, plus the
/// title bar, the message line and the footer. It is a starting size rather
/// than a measure - the grip changes it and the workspace remembers it.
const double shaderEditorHeight = 460;

/// Where an effect or driver sits: a layer's stack, a layer's drivers, or the
/// boxes of a node graph. All are read as staged instances and committed
/// whole, so an edit to a shader or an expression is one op and one undo step.
final StagedEdit _drawn = StagedEdit();

void _drawStaged(UuidValue project, void Function() write) =>
    _drawn.tick(ProjectReference(internalid: project), write);

void _committed(void Function() write) {
  try {
    write();
  } finally {
    _drawn.cancel();
  }
}

void dropDrawnPreview() => _drawn.cancel();

class InstanceHome {
  final List<BridgeEffectInstance> Function() read;

  /// Commits what [read] handed out. Throws when the document moved under it.
  final void Function(List<BridgeEffectInstance> instances) commit;

  /// Draws the frame with these instances and commits nothing. Null where
  /// there is nothing to draw into.
  final void Function(List<BridgeEffectInstance> instances)? draw;

  /// [commit], with the wire into socket [port] of box [node] taken off in
  /// the same op. Null where the instances have no sockets of their own.
  final void Function(
          List<BridgeEffectInstance> instances, UuidValue node, String port)?
      commitUnplugging;

  const InstanceHome({
    required this.read,
    required this.commit,
    this.draw,
    this.commitUnplugging,
  });

  factory InstanceHome.layer(LayerReference layer,
          {List<BridgeEffectInstance> Function()? read}) =>
      InstanceHome(
        read: read ?? layer.getEffects,
        commit: (stack) => _committed(() => layer.setEffects(effects: stack)),
        draw: (stack) => _drawStaged(
            layer.internalprojectId, () => layer.setEffects(effects: stack)),
      );

  /// The wiring is read at the commit, so it is the graph as it stands then.
  factory InstanceHome.drivers(LayerReference layer) => InstanceHome(
        read: layer.getGraphDrivers,
        commit: (drivers) => _committed(() => layer.setGraph(
            drivers: drivers, wiring: layer.getGraph().wiring)),
        draw: (drivers) => _drawStaged(
            layer.internalprojectId,
            () => layer.setGraph(
                drivers: drivers, wiring: layer.getGraph().wiring)),
        commitUnplugging: (drivers, node, port) {
          final w = layer.getGraph().wiring;
          final socket = BridgeInputRef.param(
              node: BridgeNodeRef.driver(node), port: port);
          layer.setGraph(
            drivers: drivers,
            wiring: BridgeGraphWiring(
              edges: [
                for (final e in w.edges)
                  if (e.to != socket) e,
              ],
              layout: w.layout,
              exposed: w.exposed,
              groups: w.groups,
              outUnwired: w.outUnwired,
            ),
          );
        },
      );

  /// The wiring is read at the commit, so it is the graph as it stands then.
  factory InstanceHome.graph(CompositionReference graph) => InstanceHome(
        read: graph.getNodeGraphInstances,
        commit: (instances) => _committed(() => graph.setNodeGraph(
            instances: instances, wiring: graph.getNodeGraph().wiring)),
        draw: (instances) => _drawStaged(
            graph.internalproject,
            () => graph.setNodeGraph(
                instances: instances, wiring: graph.getNodeGraph().wiring)),
        commitUnplugging: (instances, node, port) {
          final w = graph.getNodeGraph().wiring;
          graph.setNodeGraph(
            instances: instances,
            wiring: BridgeCompWiring(
              reads: w.reads,
              inputs: w.inputs,
              output: w.output,
              edges: [
                for (final e in w.edges)
                  if (e.to != node || e.toPort != port) e,
              ],
              layout: w.layout,
              exposed: w.exposed,
              groups: w.groups,
            ),
          );
        },
      );
}

/// Put [source] on one effect in [home] and commit it.
///
/// The one write both ways of getting text onto a Custom shader go through,
/// the editor's Apply and `Load from file…`, so an edit is one op and one
/// undo step whichever gesture made it. [origin] is the file the text was read
/// from, or null for text somebody typed.
///
/// Answers whether it landed: false when the effect has gone from the stack
/// under the window, where re-reading is the recovery and half a write would be
/// worse than none.
bool applyShaderSource({
  required InstanceHome home,
  required UuidValue effect,
  required String source,
  String? origin,
}) {
  final stack = home.read();
  for (final instance in stack) {
    if (instance.id() != effect) continue;
    instance.setShaderSource(source: source, origin: origin);
    try {
      home.commit(stack);
    } catch (_) {
      // The stack changed under us; re-reading is the recovery.
      return false;
    }
    return true;
  }
  return false;
}

/// What the engine makes of [source] on this effect, without committing it.
///
/// The source is staged on a handle and never committed, so the document does
/// not move: this is a question, not an edit. Null when the effect has gone.
BridgeShaderStatus? shaderStatusFor({
  required InstanceHome home,
  required UuidValue effect,
  required String source,
}) {
  for (final instance in home.read()) {
    if (instance.id() != effect) continue;
    instance.setShaderSource(source: source, origin: null);
    return instance.shaderStatus();
  }
  return null;
}

/// Press one of a Custom shader's two buttons, wherever the shader sits
/// (docs/impl/custom-shader.md §1.1, §3.2).
///
/// Both belong to the frontend: one opens a file dialogue, the other the
/// editor window, and the engine could answer neither. Answers whether [param]
/// was one of them. [onApplied] runs when text landed.
bool pressShaderButton({
  required BuildContext context,
  required InstanceHome home,
  required UuidValue effect,
  required String param,
  required VoidCallback onApplied,
}) {
  switch (param) {
    case 'load_from_file':
      unawaited(_loadShader(context, home, effect, onApplied));
    case 'edit':
      unawaited(() async {
        if (await showShaderEditor(
                context: context, home: home, effect: effect) &&
            context.mounted) {
          onApplied();
        }
      }());
    default:
      return false;
  }
  return true;
}

/// Press one of an Expression box's buttons, wherever the box sits.
///
/// Edit expression opens the dialogue on its text. Add input and Remove input
/// change how many numbers the text can read, one op each. Answers whether
/// [param] was one of them. [onApplied] runs when something landed.
bool editExpressionOn({
  required BuildContext context,
  required InstanceHome home,
  required UuidValue effect,
  required String param,
  required VoidCallback onApplied,
}) {
  switch (param) {
    case 'edit':
      unawaited(_editExpressionText(context, home, effect, onApplied));
    case 'add_input' || 'remove_input':
      final staged = home.read();
      final instance = staged.where((i) => i.id() == effect).firstOrNull;
      if (instance == null) return true;
      try {
        if (param == 'add_input') {
          if (instance.addExpressionInput() == null) return true;
          home.commit(staged);
        } else {
          final gone = instance.removeExpressionInput();
          if (gone == null) return true;
          // The input's wire goes with it, or the graph would name a socket
          // that is no longer there and the whole edit would be refused.
          if (home.commitUnplugging case final unplug?) {
            unplug(staged, effect, gone);
          } else {
            home.commit(staged);
          }
        }
      } catch (_) {
        // The graph changed under the press; re-reading is the recovery.
        return true;
      }
      onApplied();
    default:
      return false;
  }
  return true;
}

Future<void> _editExpressionText(BuildContext context, InstanceHome home,
    UuidValue effect, VoidCallback onApplied) async {
  final box = home.read().where((i) => i.id() == effect).firstOrNull;
  if (box == null) return;
  final held = box.expressionSource();
  final asked = await showExpressionDialogFrb(
    context: context,
    initial: held,
    // A box with no text yet starts in the language new expressions do.
    language: held.trim().isEmpty
        ? Provider.of<LumitUiState>(context, listen: false)
            .workspace
            .defaultExpressionLanguage
        : box.expressionLanguage(),
  );
  if (asked == null || !context.mounted) return;
  final staged = home.read();
  final instance = staged.where((i) => i.id() == effect).firstOrNull;
  if (instance == null) return;
  instance.setExpressionSource(source: asked.text);
  instance.setExpressionLanguage(language: asked.language);
  try {
    home.commit(staged);
  } catch (_) {
    // The graph changed under the dialogue; re-reading is the recovery.
    return;
  }
  onApplied();
}

/// Read a `.wgsl` somebody sent and copy its text onto `effect` (§1.1, §6).
///
/// The **text** is copied, not a reference to the file: a project must be one
/// file that opens on another machine, so the path is kept only as a memory of
/// where it came from and is never read at render.
///
/// A file that will not read leaves the instance exactly as it was: the
/// dialogue was the gesture, and half a shader is worse than none.
Future<void> _loadShader(BuildContext context, InstanceHome home,
    UuidValue effect, VoidCallback onApplied) async {
  final path = await pickShaderToOpen();
  if (path == null || !context.mounted) return;
  final String text;
  try {
    text = File(path).readAsStringSync();
  } catch (_) {
    context.read<LumitState>().postNotice(l10n.keymapFileUnreadable, error: true);
    return;
  }
  final built =
      home.read().any((i) => i.id() == effect && i.shaderGraph() != null);
  if (built && !await _askDetach(context)) return;
  applyShaderSource(home: home, effect: effect, source: text, origin: path);
  if (context.mounted) onApplied();
}

Future<bool> _askDetach(BuildContext context) async =>
    await showLumitModal<bool>(
      context: context,
      id: 'shader-detach',
      dimBackground: false,
      builder: (close) => _DetachOffer(
        onDetach: () => close(true),
        onCancel: () => close(null),
      ),
    ) ??
    false;

/// Open the editor on one Custom shader instance, and commit what it returns.
///
/// **A shader built from its graph refuses the text editor, with one offer**
/// (docs/impl/custom-shader.md §4.1): the graph is master, so a hand edit to
/// the compiled text would be silently thrown away by the next box moved.
/// Detach keeps the compiled text, drops the graph — one staged edit, one
/// `SetLayerEffects`, one undo step — and the editor then opens on the text
/// that stayed. It is not reversible by another button, which is the honest
/// shape: the graph is gone because the user said so.
///
/// Answers whether anything was applied, so the caller can refresh the read
/// model on the edit and not on a cancel.
Future<bool> showShaderEditor({
  required BuildContext context,
  required InstanceHome home,
  required UuidValue effect,
  /// Draw the frame as this text would draw it, without committing
  /// anything - the live preview (Airyz, 2026-09-01: "having to click apply
  /// is kind of annoying while editing the shader"). Left out, the text is
  /// staged on the effect and handed to [InstanceHome.draw].
  void Function(String source)? preview,
}) async {
  final draw = home.draw;
  preview ??= draw == null
      ? null
      : (source) {
          final staged = home.read();
          for (final instance in staged) {
            if (instance.id() != effect) continue;
            instance.setShaderSource(source: source, origin: null);
            draw(staged);
            return;
          }
        };
  String? held;
  var hasGraph = false;
  for (final instance in home.read()) {
    if (instance.id() != effect) continue;
    held = instance.shaderSource() ?? '';
    hasGraph = instance.shaderGraph() != null;
    break;
  }
  if (held == null) return false;
  if (hasGraph) {
    if (!await _askDetach(context) || !context.mounted) return false;
    final stack = home.read();
    var found = false;
    for (final instance in stack) {
      if (instance.id() != effect) continue;
      instance.detachShaderGraph();
      held = instance.shaderSource() ?? '';
      found = true;
      break;
    }
    if (!found) return false;
    try {
      home.commit(stack);
    } catch (_) {
      // The stack changed under the offer; re-reading is the recovery.
      return false;
    }
  }
  final source = held ?? '';

  final applied = await showLumitModal<String>(
    context: context,
    id: 'shader-editor',
    // **Resizable** (Airyz, 2026-09-01: "writing the shader in this tiny view
    // is pretty annoying"). The window carries the size, the grip changes it,
    // and the placement is remembered per id - all of which showLumitModal
    // already does; this window simply never asked. The floor is a well worth
    // typing in, not the modal's own 320x240.
    dimBackground: false,
    initialSize: const Size(shaderEditorWidth, shaderEditorHeight),
    minSize: const Size(360, 280),
    builder: (close) => _ShaderEditor(
      source: source,
      status: (text) =>
          shaderStatusFor(home: home, effect: effect, source: text),
      preview: preview,
      onApply: close,
      onCancel: () => close(null),
    ),
  );
  dropDrawnPreview();
  if (applied == null) return hasGraph;
  return applyShaderSource(home: home, effect: effect, source: applied) ||
      hasGraph;
}

class _DetachOffer extends StatelessWidget {
  final VoidCallback onDetach;
  final VoidCallback onCancel;

  const _DetachOffer({required this.onDetach, required this.onCancel});

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    return DialogFrame(
      width: 420,
      children: [
        dialogTitleBar(
          t,
          title: l10n.shaderDetachTitle,
          onClose: onCancel,
          keyPrefix: 'shader-detach',
        ),
        Padding(
          padding: const EdgeInsets.all(dialogPadding),
          child: Text(l10n.shaderDetachBody, style: t.small),
        ),
        dialogFooter(
          t,
          keyPrefix: 'shader-detach',
          actions: [
            HouseButton(
              key: const ValueKey<String>('shader-detach-cancel'),
              onPressed: onCancel,
              child: Text(l10n.cancel),
            ),
            HouseButton(
              key: const ValueKey<String>('shader-detach-confirm'),
              primary: true,
              padding: const EdgeInsets.symmetric(horizontal: 16),
              onPressed: onDetach,
              child: Text(l10n.shaderDetachAction),
            ),
          ],
        ),
      ],
    );
  }
}

class _ShaderEditor extends StatefulWidget {
  final String source;
  final BridgeShaderStatus? Function(String) status;
  final void Function(String source)? preview;
  final ValueChanged<String> onApply;
  final VoidCallback onCancel;

  const _ShaderEditor({
    required this.source,
    required this.status,
    required this.preview,
    required this.onApply,
    required this.onCancel,
  });

  @override
  State<_ShaderEditor> createState() => _ShaderEditorState();
}

class _ShaderEditorState extends State<_ShaderEditor> {
  late final TextEditingController _text =
      ExpressionTextEditingController(text: widget.source, language: "wgsl");
  final ScrollController _scroll = ScrollController();

  BridgeShaderStatus? _status;

  /// The pause in the typing that asks for the next one. A keystroke is not a
  /// question: ten of them in a second ask once, when the tenth has settled.
  Timer? _settle;

  /// The text the last question was asked about, so a selection change - which
  /// notifies exactly as a keystroke does - does not ask it again.
  late String _asked = widget.source;

  @override
  void initState() {
    super.initState();
    _status = widget.status(_text.text);
    _text.addListener(_typed);
  }

  @override
  void dispose() {
    _settle?.cancel();
    _text.removeListener(_typed);
    _text.dispose();
    _scroll.dispose();
    super.dispose();
  }

  void _typed() {
    // A controller notifies on **selection** as well as on text, and a mouse
    // drag across a page of code is a great many of those. Only a change to
    // the words is a new question.
    if (_text.text == _asked) return;
    _asked = _text.text;
    // The line numbers follow the text as it is typed; the compiler's opinion
    // waits for a pause.
    setState(() {});
    _settle?.cancel();
    _settle = Timer(const Duration(milliseconds: 400), () {
      if (!mounted) return;
      final status = widget.status(_text.text);
      setState(() => _status = status);
      // **Live preview, but only of text that compiles** (Airyz). The same
      // settle that asks the compiler draws the answer, so ten keystrokes
      // are one compile and one frame. Half-typed text is left showing the
      // last picture rather than flashing to an unstyled one: a broken
      // shader renders as a passthrough, and a layer blinking on every
      // other keystroke is the punishment UI docs/15 forbids. The message
      // line is what says the compiler is unhappy, which is its job.
      if (status != null && status.error == null) {
        widget.preview?.call(_text.text);
      }
    });
  }

  void _apply() => widget.onApply(_text.text);

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    return Focus(
      // Ctrl+Enter applies from wherever the caret is — the chord a code box
      // needs, because Enter itself belongs to the text (the window's default
      // action, reachable without leaving the keyboard).
      onKeyEvent: (_, event) {
        if (event is! KeyDownEvent) return KeyEventResult.ignored;
        final enter = event.logicalKey == LogicalKeyboardKey.enter ||
            event.logicalKey == LogicalKeyboardKey.numpadEnter;
        if (!enter || !ctrlHeld()) {
          return KeyEventResult.ignored;
        }
        _apply();
        return KeyEventResult.handled;
      },
      child: DialogFrame(
        // No width of its own: the window has the size, so the grip can
        // change it.
        children: [
          dialogTitleBar(
            t,
            title: l10n.shaderEditorTitle,
            onClose: widget.onCancel,
            keyPrefix: 'shader-editor',
          ),
          Expanded(
            child: Padding(
              padding: const EdgeInsets.all(dialogPadding),
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: [
                  // The well takes the height the window has left, so dragging
                  // the grip down is more code on screen rather than more air.
                  Expanded(child: _CodeWell(text: _text, scroll: _scroll)),
                  const SizedBox(height: 8),
                  _message(t),
                ],
              ),
            ),
          ),
          dialogFooter(
            t,
            keyPrefix: 'shader-editor',
            actions: [
              HouseButton(
                key: const ValueKey<String>('shader-editor-cancel'),
                onPressed: widget.onCancel,
                child: Text(l10n.cancel),
              ),
              HouseButton(
                key: const ValueKey<String>('shader-editor-apply'),
                primary: true,
                padding: const EdgeInsets.symmetric(horizontal: 16),
                onPressed: _apply,
                child: Text(l10n.apply),
              ),
            ],
          ),
        ],
      ),
    );
  }

  /// What the compiler makes of the text: its own sentence when it refuses,
  /// one line per annotation it could not read, and a quiet confirmation when
  /// it is happy. An empty box says nothing — a shader nobody has written yet
  /// is not a broken one.
  ///
  /// Never red and never an alarm: the composition is still compositing, the
  /// effect is drawing the last program that worked, and this is the sentence
  /// that says so (§3.2).
  Widget _message(LumitTheme t) {
    final status = _status;
    final error = status?.error;
    final notes = status?.notes ?? const <String>[];
    final blank = _text.text.trim().isEmpty;
    return Column(
      key: const ValueKey<String>('shader-editor-message'),
      crossAxisAlignment: CrossAxisAlignment.start,
      mainAxisSize: MainAxisSize.min,
      children: [
        if (error != null)
          Text(error, style: t.small.copyWith(color: t.error))
        else if (!blank)
          Text(l10n.shaderCompiles, style: t.small.copyWith(color: t.textMuted)),
        for (final note in notes)
          Text(note, style: t.small.copyWith(color: t.textMuted)),
      ],
    );
  }
}

/// The code well: a monospaced page with its lines numbered down the left.
///
/// The gutter is not a second scrolling box — two scroll views sharing one
/// position is a Flutter error waiting to happen — it is the numbers drawn
/// once and slid by however far the text has scrolled, which is the whole of
/// what following it means. Both take the same text style, so line 40 in the
/// gutter is beside line 40 in the text.
///
/// **Code does not wrap** (Airyz, 2026-09-01: "i think it'd be better rly if
/// the text didn't wrap, and it was horizontally scrollable instead"). A
/// multiline field has one axis and no `softWrap`, so the way to stop it
/// wrapping is to lay it out at its own unwrapped width inside a horizontal
/// viewport, which is what the [SingleChildScrollView] below is for. The
/// width is measured from the longest line in a monospaced face, so it is one
/// character's width times a count rather than a layout pass.
///
/// It also settles an old wrong: the gutter draws one number per newline and
/// slides by the vertical offset, which is only true while no line wraps. A
/// wrapped line took two rows and one number, and every number below it was
/// out by one. Without wrapping, line N is at N × the line height, which is
/// the assumption the gutter was built on all along.
class _CodeWell extends StatelessWidget {
  final TextEditingController text;
  final ScrollController scroll;

  const _CodeWell({required this.text, required this.scroll});

  /// The gutter's width: room for four digits at the mono size, which is more
  /// lines than a shader the grammar can carry will ever have.
  static const double gutterWidth = 30;

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    // An explicit line height on both, because "the numbers line up with the
    // lines" is the only thing the gutter has to be right about.
    final code = t.mono.copyWith(color: t.textPrimary, height: 1.4);
    final numbers = code.copyWith(color: t.textMuted);
    final lines = '\n'.allMatches(text.text).length + 1;
    final probe = TextPainter(
      text: TextSpan(text: 'M', style: code),
      textDirection: TextDirection.ltr,
    )..layout();
    final longest = text.text
        .split('\n')
        .fold<int>(0, (most, line) => line.length > most ? line.length : most);
    return Row(
      mainAxisAlignment: MainAxisAlignment.start,
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        SizedBox(
          width: gutterWidth,
          child: ClipRect(
            child: AnimatedBuilder(
              animation: scroll,
              // Built once and only moved, so a scroll lays out no numbers.
              builder: (context, numbered) => OverflowBox(
                alignment: Alignment.topRight,
                maxHeight: double.infinity,
                child: Transform.translate(
                  offset: Offset(
                      0, -(scroll.hasClients ? scroll.offset : 0.0)),
                  child: numbered,
                ),
              ),
              child: Padding(
                // The 3 above matches the well's own inset, so line one
                // starts level with the caret; the 6 to the right is the
                // air between a number and its line.
                padding: const EdgeInsets.only(top: 3, right: 6),
                child: Text(
                  [for (var i = 1; i <= lines; i++) '$i'].join('\n'),
                  textAlign: TextAlign.right,
                  style: numbers,
                ),
              ),
            ),
          ),
        ),
        Expanded(
          child: LayoutBuilder(
            builder: (context, box) {
              // At least the room the row gives it, so a short shader still
              // fills the well and the caret has somewhere to sit; wider when
              // a line is longer than that, which is what scrolls.
              final wanted = longest * probe.width + probe.width * 2;
              final width =
                  wanted > box.maxWidth ? wanted : box.maxWidth;
              return SingleChildScrollView(
                key: const ValueKey<String>('shader-editor-hscroll'),
                scrollDirection: Axis.horizontal,
                child: SizedBox(
                  width: width,
                  height: double.infinity,
                  child: _RevealCaret(
                    child: HouseTextField(
                      key: const ValueKey<String>('shader-editor-code'),
                      controller: text,
                      multiline: true,
                      indentOnTab: true,
                      scrollController: scroll,
                      autofocus: true,
                      topAlign: true,
                      style: code,
                      // The width is the box above's, not a number of this
                      // field's own - an infinity inside a horizontal viewport
                      // has nothing to be infinite against.
                      width: width,
                    ),
                  ),
                ),
              );
            },
          ),
        ),
      ],
    );
  }
}

/// Keeps the sideways scroll on the caret, or on the pointer during a drag.
///
/// With text selected, the field asks to show the last selected box rather
/// than the caret, and on a long line that box runs to the line's end. So a
/// drag down past one swung the code sideways. Mid-drag the caret is no
/// better: on a short line it sits at the line's end, well left of the
/// pointer when the code is scrolled right. So while a button is held the
/// request is narrowed to the pointer's column, and otherwise to the caret.
class _RevealCaret extends SingleChildRenderObjectWidget {
  const _RevealCaret({required super.child});

  @override
  RenderObject createRenderObject(BuildContext context) => _RenderRevealCaret();
}

class _RenderRevealCaret extends RenderProxyBox {
  /// Where the pointer is while a button is held, in global coordinates.
  Offset? _pressed;

  @override
  void handleEvent(PointerEvent event, BoxHitTestEntry entry) {
    if (event is PointerDownEvent || event is PointerMoveEvent) {
      _pressed = event.position;
    } else if (event is PointerUpEvent || event is PointerCancelEvent) {
      _pressed = null;
    }
  }

  @override
  void showOnScreen({
    RenderObject? descendant,
    Rect? rect,
    Duration duration = Duration.zero,
    Curve curve = Curves.ease,
  }) {
    if (rect != null && descendant is RenderEditable) {
      final double? x = switch ((_pressed, descendant.selection)) {
        (final pressed?, _) => descendant.globalToLocal(pressed).dx,
        (_, final selection?) =>
          descendant.getLocalRectForCaret(selection.extent).left,
        _ => null,
      };
      if (x != null) rect = Rect.fromLTRB(x, rect.top, x + 1, rect.bottom);
    }
    super.showOnScreen(
        descendant: descendant, rect: rect, duration: duration, curve: curve);
  }
}
