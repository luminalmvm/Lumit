import 'dart:async';
import 'dart:io' show File;
import 'dart:math' as math;
import 'dart:ui' as ui;

import 'package:file_selector/file_selector.dart';
import 'package:flutter/gestures.dart' show PointerScrollEvent;
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';

import '../l10n/strings.dart';
import '../panels/timeline_extras_frb.dart' show showMenuAt;
import '../state/file_dialogs.dart' show whilePicking;
import '../state/keymap.dart' show chordLabel, wheelDelta;
import '../state/portfolio.dart';
import '../widgets/controls.dart';
import 'dialog_frame.dart';
import 'portfolio_popups.dart' show portfolioLabel, portfolioWell;

Future<void> showPortfolioPictureMenu(BuildContext context, Offset at,
        {required bool has,
        required ValueChanged<Uint8List?> picked,
        required VoidCallback refused}) =>
    showMenuAt<void>(
      context: context,
      position: at,
      rows: (close) => [
        MenuRow(
          key: const ValueKey('portfolio-picture-choose'),
          onPressed: () {
            close(null);
            unawaited(() async {
              final file = await whilePicking(() => openFile(acceptedTypeGroups: [
                XTypeGroup(
                    label: l10n.portfolioPicture,
                    extensions: const ['png', 'jpg', 'jpeg', 'webp'])
              ]));
              if (file == null || !context.mounted) return;
              final ui.Image image;
              try {
                final codec = await ui.instantiateImageCodec(
                    await File(file.path).readAsBytes());
                image = (await codec.getNextFrame()).image;
              } catch (_) {
                return refused();
              }
              if (!context.mounted) return image.dispose();
              final png = await cropPortfolioPicture(context, image);
              if (png != null) picked(png);
            }());
          },
          child: MenuLabel(l10n.portfolioPictureChoose),
        ),
        if (has)
          MenuRow(
            key: const ValueKey('portfolio-picture-remove'),
            onPressed: () {
              close(null);
              picked(null);
            },
            child: MenuLabel(l10n.portfolioPictureRemove),
          ),
      ],
    );

Future<void> showPortfolioPageMenu(BuildContext context, PortfolioItem item, Offset where,
    {required VoidCallback open,
    required VoidCallback rename,
    required VoidCallback feature,
    required VoidCallback? earlier,
    required VoidCallback? later,
    required VoidCallback remove}) {
  MenuRow row(String id, String words, String keys, VoidCallback? run) =>
      MenuRow(
        key: ValueKey<String>('portfolio-menu-$id'),
        enabled: run != null,
        onPressed: run ?? () {},
        child: Row(children: [
          Expanded(child: MenuLabel(words, enabled: run != null)),
          Builder(
            builder: (context) {
              final t = ThemeScope.of(context).theme;
              return Text(chordLabel(keys),
                  style: t.mono.copyWith(fontSize: 10, color: t.textMuted));
            },
          ),
        ]),
      );
  return showMenuAt<void>(
    context: context,
    position: where,
    width: 220,
    rows: (close) {
      VoidCallback? go(VoidCallback? f) => f == null
          ? null
          : () {
              close(null);
              f();
            };
      return [
        if (item is PortfolioPiece)
          row('open', l10n.portfolioMenuOpen, 'Enter', go(open)),
        row('rename', l10n.rename, 'F2', go(rename)),
        if (item is PortfolioPiece && item.removed == null)
          row(
              'feature',
              item.featured ? l10n.portfolioUnfeature : l10n.portfolioFeature,
              'F',
              go(feature)),
        const MenuDivider(),
        row('earlier', l10n.portfolioMenuEarlier, 'Alt+ArrowLeft', go(earlier)),
        row('later', l10n.portfolioMenuLater, 'Alt+ArrowRight', go(later)),
        const MenuDivider(),
        row('remove', l10n.portfolioRemove, 'Delete', go(remove)),
      ];
    },
  );
}

Future<void> showPortfolioShelfMenu(BuildContext context, Offset where,
    {required bool on,
    required VoidCallback? toggle,
    required VoidCallback previews,
    required VoidCallback copy}) {
  MenuRow row(String id, Widget label, VoidCallback? run,
          void Function(void) close) =>
      MenuRow(
        key: ValueKey<String>('portfolio-shelf-menu-$id'),
        enabled: run != null,
        onPressed: () {
          close(null);
          run?.call();
        },
        child: label,
      );
  return showMenuAt<void>(
    context: context,
    position: where,
    width: 220,
    rows: (close) => [
      row('show', MenuLabel(l10n.portfolioShowOn, ticked: on), toggle, close),
      row('previews', MenuLabel(l10n.portfolioOpenInPreviews), previews,
          close),
      row('copy', MenuLabel(l10n.reviewCopyLink), copy, close),
    ],
  );
}

typedef PortfolioAppeal = ({
  String text,
  ({String name, String address, String phone})? counter
});

Future<void> askPortfolioAppeal(BuildContext context, PortfolioRemoval removal,
    String subject,
    {required Future<String?> Function(PortfolioAppeal) send}) async {
  TextEditingController capped(int most, {bool newlines = false}) {
    final c = TextEditingController();
    c.addListener(() {
      final fixed = portfolioText(c.text, most, newlines: newlines);
      if (fixed != c.text) {
        c.value = TextEditingValue(
            text: fixed,
            selection: TextSelection.collapsed(offset: fixed.length));
      }
    });
    return c;
  }

  final why = capped(2000, newlines: true);
  final name = capped(100);
  final address = capped(300);
  final phone = capped(40);
  var sworn = false, sending = false;
  String? refused;
  final counter = removal.copyright;
  await showLumitModal<void>(
    context: context,
    id: 'portfolio-appeal',
    builder: (close) => ListenableBuilder(
      listenable: Listenable.merge([why, name, address, phone]),
      builder: (context, _) => StatefulBuilder(builder: (context, again) {
        final t = ThemeScope.of(context).theme;
        Widget field(String id, String label, TextEditingController c,
                {bool tall = false}) =>
            Column(
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                portfolioLabel(t, label),
                portfolioWell(t, 'portfolio-appeal-$id', c,
                    multiline: tall, height: tall ? 72 : dialogControlHeight),
              ],
            );
        final ready = why.text.trim().isNotEmpty &&
            (!counter ||
                (name.text.trim().isNotEmpty &&
                    address.text.trim().isNotEmpty &&
                    phone.text.trim().length >= 3 &&
                    sworn));
        Future<void> go() async {
          again(() {
            sending = true;
            refused = null;
          });
          final no = await send((
            text: why.text.trim(),
            counter: counter
                ? (
                    name: name.text.trim(),
                    address: address.text.trim(),
                    phone: phone.text.trim(),
                  )
                : null,
          ));
          if (!context.mounted) return;
          if (no == null) return close(null);
          again(() {
            sending = false;
            refused = no;
          });
        }

        return DialogFrame(
          width: 440,
          children: [
            dialogTitleBar(t,
                title: counter
                    ? l10n.portfolioCounterTitle
                    : l10n.portfolioAppealTitle,
                subject: subject,
                onClose: () => close(null),
                keyPrefix: 'portfolio-appeal'),
            Padding(
              padding: const EdgeInsets.all(dialogPadding),
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: [
                  field('why', l10n.portfolioAppealWhy, why, tall: true),
                  if (counter) ...[
                    const SizedBox(height: 10),
                    Row(
                      children: [
                        Expanded(
                            child:
                                field('name', l10n.portfolioAppealName, name)),
                        const SizedBox(width: 8),
                        Expanded(
                            child: field(
                                'phone', l10n.portfolioAppealPhone, phone)),
                      ],
                    ),
                    const SizedBox(height: 10),
                    field('address', l10n.portfolioAppealAddress, address),
                    const SizedBox(height: 10),
                    GestureDetector(
                      key: const ValueKey('portfolio-appeal-sworn'),
                      behavior: HitTestBehavior.opaque,
                      onTap: () => again(() => sworn = !sworn),
                      child: Row(
                        crossAxisAlignment: CrossAxisAlignment.start,
                        children: [
                          HouseCheckbox(
                              value: sworn,
                              onChanged: (v) => again(() => sworn = v)),
                          const SizedBox(width: 8),
                          Expanded(
                            child: Text(l10n.portfolioCounterStatement,
                                style: t.body.copyWith(height: 1.45)),
                          ),
                        ],
                      ),
                    ),
                    const SizedBox(height: 10),
                    Text(l10n.portfolioCounterShared,
                        style: t.small.copyWith(color: t.textSecondary)),
                  ],
                  if (refused case final no?)
                    Padding(
                      padding: const EdgeInsets.only(top: 8),
                      child: Text(no,
                          key: const ValueKey('portfolio-appeal-error'),
                          style: t.small.copyWith(color: t.error)),
                    ),
                ],
              ),
            ),
            dialogFooter(t, keyPrefix: 'portfolio-appeal', actions: [
              dialogPlainAction(t,
                  key: const ValueKey('portfolio-appeal-cancel'),
                  label: l10n.cancel,
                  onPressed: () => close(null)),
              dialogFilledAction(t,
                  key: const ValueKey('portfolio-appeal-send'),
                  label: l10n.portfolioSend,
                  onPressed: ready && !sending ? () => unawaited(go()) : null),
            ]),
          ],
        );
      }),
    ),
  );
  for (final c in [why, name, address, phone]) {
    c.dispose();
  }
}

Future<Uint8List?> cropPortfolioPicture(
    BuildContext context, ui.Image image) async {
  final crop = await showLumitModal<Rect>(
    context: context,
    id: 'portfolio-crop',
    builder: (close) => _Crop(image: image, onDone: close),
  );
  if (crop == null) {
    image.dispose();
    return null;
  }
  const side = 512;
  final recorder = ui.PictureRecorder();
  Canvas(recorder).drawImageRect(image, crop,
      const Rect.fromLTWH(0, 0, 512, 512), Paint()..filterQuality = FilterQuality.high);
  final square = await recorder.endRecording().toImage(side, side);
  final png = await square.toByteData(format: ui.ImageByteFormat.png);
  square.dispose();
  image.dispose();
  return png?.buffer.asUint8List();
}

class _Crop extends StatefulWidget {
  final ui.Image image;
  final void Function(Rect?) onDone;
  const _Crop({required this.image, required this.onDone});

  @override
  State<_Crop> createState() => _CropState();
}

class _CropState extends State<_Crop> {
  static const double _box = 280;
  double _zoom = 1;
  Offset _centre = const Offset(0.5, 0.5);

  ui.Image get _image => widget.image;

  Rect get _crop {
    final short = math.min(_image.width, _image.height).toDouble();
    final side = short / _zoom;
    final w = _image.width.toDouble(), h = _image.height.toDouble();
    final cx = (_centre.dx * w).clamp(side / 2, w - side / 2);
    final cy = (_centre.dy * h).clamp(side / 2, h - side / 2);
    return Rect.fromCenter(center: Offset(cx, cy), width: side, height: side);
  }

  void _pan(Offset by) {
    final to = _crop.center - by * (_crop.width / _box);
    setState(() =>
        _centre = Offset(to.dx / _image.width, to.dy / _image.height));
  }

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    return DialogFrame(
      width: 320,
      children: [
        dialogTitleBar(t,
            title: l10n.portfolioPicture,
            onClose: () => widget.onDone(null),
            keyPrefix: 'portfolio-crop'),
        Padding(
          padding: const EdgeInsets.all(dialogPadding),
          child: Column(
            children: [
              Listener(
                onPointerSignal: (e) {
                  if (e is PointerScrollEvent) {
                    setState(() => _zoom = (_zoom *
                            (wheelDelta(e) > 0 ? 0.92 : 1.08))
                        .clamp(1, 6));
                  }
                },
                child: MouseRegion(
                  cursor: SystemMouseCursors.move,
                  child: GestureDetector(
                    key: const ValueKey('portfolio-crop-area'),
                    onPanUpdate: (d) => _pan(d.delta),
                    child: SizedBox(
                      width: _box,
                      height: _box,
                      child: CustomPaint(
                        painter: _CropPainter(
                            _image, _crop, t.surface0, t.textPrimary),
                      ),
                    ),
                  ),
                ),
              ),
              const SizedBox(height: 12),
              HouseSlider(
                key: const ValueKey('portfolio-crop-zoom'),
                value: _zoom,
                min: 1,
                max: 6,
                width: _box,
                showValue: false,
                onChanged: (v) => setState(() => _zoom = v),
              ),
            ],
          ),
        ),
        dialogFooter(t, keyPrefix: 'portfolio-crop', actions: [
          dialogPlainAction(t,
              key: const ValueKey('portfolio-crop-cancel'),
              label: l10n.cancel,
              onPressed: () => widget.onDone(null)),
          dialogFilledAction(t,
              key: const ValueKey('portfolio-crop-use'),
              label: l10n.portfolioPictureUse,
              onPressed: () => widget.onDone(_crop)),
        ]),
      ],
    );
  }
}

class _CropPainter extends CustomPainter {
  final ui.Image image;
  final Rect crop;
  final Color wash, ring;
  const _CropPainter(this.image, this.crop, this.wash, this.ring);

  @override
  void paint(Canvas canvas, Size size) {
    final box = Offset.zero & size;
    canvas.drawImageRect(
        image, crop, box, Paint()..filterQuality = FilterQuality.medium);
    final circle = Path()..addOval(box.deflate(1));
    final outside =
        Path.combine(PathOperation.difference, Path()..addRect(box), circle);
    canvas.drawPath(outside, Paint()..color = wash.withValues(alpha: 0.72));
    canvas.drawPath(
        circle,
        Paint()
          ..color = ring
          ..style = PaintingStyle.stroke
          ..strokeWidth = 1.5);
  }

  @override
  bool shouldRepaint(_CropPainter old) =>
      old.crop != crop || old.image != image;
}
