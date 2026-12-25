// Text animations you pick by name: a fresh animator with its rows set and a
// second of keys laid from the playhead.
//
// Most of them slide a soft-edged range off the words. A Ramp selector gives
// every letter past its end the full offset and every letter before its start
// none, so a range a quarter of the words wide, slid from just before the first
// letter to just past the last, lets go of each letter in its turn. Type on is
// the hard edge of that, on Range start.

import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/src/rust/api/assets.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';

import '../l10n/strings.dart';
import '../shell/menu_bar_frb.dart' show MenuEntry;
import '../shell/menu_layer_frb.dart' show onSelection;
import 'graph_maths.dart' show easyEase, turnedSides;
import '../state/font_axes.dart';
import 'text_animator_rows_frb.dart';
import 'package:lumit_flutter/state/group_clock.dart';

/// How far the soft edge of a range reaches, per cent of the words.
const double _softEdge = 25;

/// How far Rise and Fall travel, and how wide Tracking in starts, in pixels.
const double _travel = 60;
const double _spread = 400;

enum TextAnimationPreset {
  fadeByLetter,
  fadeByWord,
  typeOn,
  riseByLetter,
  fallByWord,
  scaleByLetter,
  trackingIn;

  String get title => switch (this) {
        fadeByLetter => l10n.textPresetFadeByLetter,
        fadeByWord => l10n.textPresetFadeByWord,
        typeOn => l10n.textPresetTypeOn,
        riseByLetter => l10n.textPresetRiseByLetter,
        fallByWord => l10n.textPresetFallByWord,
        scaleByLetter => l10n.textPresetScaleByLetter,
        trackingIn => l10n.textPresetTrackingIn,
      };
}

List<BridgeTextAnimator> textPresetAnimators(
  TextAnimationPreset preset,
  CompositionReference comp,
  int frame,
) {
  final last = frame + comp.fps().round();
  BridgeScalar sweep(double from, double to, {bool eased = true}) {
    final ease = eased ? easyEase : const BridgeSideInterp.linear();
    BridgeKeyframe key(int at, double value) => BridgeKeyframe(
        time: comp.timeOfFrame(frame: at),
        value: value,
        interpIn: ease,
        interpOut: ease);
    return BridgeScalar.keyframed([key(frame, from), key(last, to)]);
  }

  /// A soft edge sliding off the words: the letters it has left are as they
  /// should be, the ones ahead of it wear the animator's rows in full.
  BridgeRangeSelector reveal(BridgeSelectorBasis basis) => BridgeRangeSelector(
        start: const BridgeScalar.static_(0),
        end: const BridgeScalar.static_(_softEdge),
        offset: sweep(-_softEdge, 100),
        basis: basis,
        shape: BridgeSelectorShape.ramp,
        curve: const [],
        mode: BridgeSelectorMode.range,
        ease: 0,
        kind: BridgeSelectorKind.range,
        radius: const BridgeScalar.static_(200),
        invert: false,
        easeHigh: const BridgeScalar.static_(0),
        easeLow: const BridgeScalar.static_(0),
        amount: const BridgeScalar.static_(100),
        delay: const BridgeScalar.static_(0.1),
        delayEase: const BridgeScalar.static_(0),
        order: BridgeStaggerOrder.forward,
        bounceAmplitude: const BridgeScalar.static_(0),
        bounceFrequency: const BridgeScalar.static_(2),
        bounceDecay: const BridgeScalar.static_(3),
        minAmount: const BridgeScalar.static_(0),
        maxAmount: const BridgeScalar.static_(100),
        wiggles: const BridgeScalar.static_(2),
        correlation: const BridgeScalar.static_(50),
        seed: 0,
        combine: BridgeSelectorCombine.add,
        units: BridgeSelectorUnits.percentage,
        randomize: false,
        delayFrames: false,
        total: false,
        repeat: BridgeStaggerRepeat.once,
        bounceLast: false,
      );

  final fresh = freshTextAnimator(preset.title);
  const hidden = BridgeScalar.static_(0);
  const characters = BridgeSelectorBasis.characters;
  const words = BridgeSelectorBasis.words;
  return switch (preset) {
    TextAnimationPreset.fadeByLetter => [
        animatorWith(fresh, selector: reveal(characters), opacity: hidden)
      ],
    TextAnimationPreset.fadeByWord => [
        animatorWith(fresh, selector: reveal(words), opacity: hidden)
      ],
    TextAnimationPreset.typeOn => [
        animatorWith(
          fresh,
          selector: BridgeRangeSelector(
            start: sweep(0, 100, eased: false),
            end: const BridgeScalar.static_(100),
            offset: const BridgeScalar.static_(0),
            basis: characters,
            shape: BridgeSelectorShape.square,
            curve: const [],
            mode: BridgeSelectorMode.range,
            ease: 0,
            kind: BridgeSelectorKind.range,
            radius: const BridgeScalar.static_(200),
            invert: false,
            easeHigh: const BridgeScalar.static_(0),
            easeLow: const BridgeScalar.static_(0),
            amount: const BridgeScalar.static_(100),
            delay: const BridgeScalar.static_(0.1),
            delayEase: const BridgeScalar.static_(0),
            order: BridgeStaggerOrder.forward,
            bounceAmplitude: const BridgeScalar.static_(0),
            bounceFrequency: const BridgeScalar.static_(2),
            bounceDecay: const BridgeScalar.static_(3),
            minAmount: const BridgeScalar.static_(0),
            maxAmount: const BridgeScalar.static_(100),
            wiggles: const BridgeScalar.static_(2),
            correlation: const BridgeScalar.static_(50),
            seed: 0,
            combine: BridgeSelectorCombine.add,
            units: BridgeSelectorUnits.percentage,
            randomize: false,
            delayFrames: false,
            total: false,
            repeat: BridgeStaggerRepeat.once,
            bounceLast: false,
          ),
          opacity: hidden,
        )
      ],
    TextAnimationPreset.riseByLetter => [
        animatorWith(fresh,
            selector: reveal(characters),
            opacity: hidden,
            positionY: const BridgeScalar.static_(_travel))
      ],
    TextAnimationPreset.fallByWord => [
        animatorWith(fresh,
            selector: reveal(words),
            opacity: hidden,
            positionY: const BridgeScalar.static_(-_travel))
      ],
    TextAnimationPreset.scaleByLetter => [
        animatorWith(fresh,
            selector: reveal(characters),
            opacity: hidden,
            scaleX: const BridgeScalar.static_(0),
            scaleY: const BridgeScalar.static_(0))
      ],
    // Two of them, as an offset only ever pushes one way: one spreads the
    // letters across the words, and one brings the spread back to the middle.
    TextAnimationPreset.trackingIn => [
        animatorWith(
          fresh,
          selector: BridgeRangeSelector(
            start: const BridgeScalar.static_(0),
            end: const BridgeScalar.static_(100),
            offset: const BridgeScalar.static_(0),
            basis: characters,
            shape: BridgeSelectorShape.ramp,
            curve: const [],
            mode: BridgeSelectorMode.range,
            ease: 0,
            kind: BridgeSelectorKind.range,
            radius: const BridgeScalar.static_(200),
            invert: false,
            easeHigh: const BridgeScalar.static_(0),
            easeLow: const BridgeScalar.static_(0),
            amount: const BridgeScalar.static_(100),
            delay: const BridgeScalar.static_(0.1),
            delayEase: const BridgeScalar.static_(0),
            order: BridgeStaggerOrder.forward,
            bounceAmplitude: const BridgeScalar.static_(0),
            bounceFrequency: const BridgeScalar.static_(2),
            bounceDecay: const BridgeScalar.static_(3),
            minAmount: const BridgeScalar.static_(0),
            maxAmount: const BridgeScalar.static_(100),
            wiggles: const BridgeScalar.static_(2),
            correlation: const BridgeScalar.static_(50),
            seed: 0,
            combine: BridgeSelectorCombine.add,
            units: BridgeSelectorUnits.percentage,
            randomize: false,
            delayFrames: false,
            total: false,
            repeat: BridgeStaggerRepeat.once,
            bounceLast: false,
          ),
          positionX: sweep(_spread, 0),
        ),
        animatorWith(fresh,
            positionX: sweep(-_spread / 2, 0), opacity: sweep(0, 100)),
      ],
  };
}

/// One preset on [layer], as one edit of its document. False on a layer with no
/// text.
bool addTextPreset(
  LayerReference layer,
  TextAnimationPreset preset,
  CompositionReference comp,
  int frame,
) =>
    addTextAnimator(layer,
        adding: textPresetAnimators(preset, comp, frame));

/// A blank animator, one by property, one by font axis, then the presets, for
/// every menu that offers them: the same list as the Timeline's Add animator.
List<MenuEntry> textPresetRows(LumitState app, LumitUiState ui) {
  bool isText(BridgeLayerEntry entry) =>
      entry.info.textSource != null;
  final comp = ui.selectedComp;
  // The axes of the picked layer's font, offered to every picked text layer.
  BridgeTextStyle? style;
  var moved = const <String>{};
  try {
    final document = ui.selectedLayer.value?.getText();
    style = document?.style;
    moved = {
      for (final a in document?.animators ?? const <BridgeTextAnimator>[])
        for (final x in a.axes) x.tag,
    };
  } catch (_) {
    // The layer has gone since it was picked.
  }
  // Asked now, answered a moment later: the row below is live, so a font
  // just switched to a variable one fills it while the menu is open.
  List<BridgeFontAxis> axesNow() => [
        if (style != null)
          for (final axis in shownFontAxes(style.family, style.face))
            if (moved.contains(axis.tag) || moved.length < maxAnimatedFontAxes)
              axis,
      ];
  axesNow();
  BridgeTextAnimator fresh(LayerReference layer, [String? what]) =>
      freshTextAnimator(
          animatorNameFor(layer.getText()?.animators ?? const [], what));
  return [
    MenuEntry(
        l10n.textAnimatorBlank,
        onSelection(app, ui, (entry) => addTextAnimator(entry.layer),
            when: isText, name: 'Animate text')),
    MenuEntry.divider(),
    for (final p in AnimatorProperty.values)
      if (!p.solidOnly)
        MenuEntry(
          p.label,
          onSelection(
            app,
            ui,
            (entry) => addTextAnimator(entry.layer,
                adding: [animatorWithProperty(fresh(entry.layer, p.label), p)]),
            when: isText,
            name: 'Animate text',
          ),
        ),
    if (style != null && style.family.isNotEmpty)
      MenuEntry.live(fontAxesArrived, () {
        final axes = axesNow();
        if (axes.isEmpty) return MenuEntry(l10n.textFontAxes, null);
        return MenuEntry.submenu(l10n.textFontAxes, [
          for (final axis in axes)
            MenuEntry(
              l10n.textAnimatorAxisLabel(axis.name),
              onSelection(
                app,
                ui,
                (entry) => addTextAnimator(entry.layer, adding: [
                  animatorWith(fresh(entry.layer, axis.name), axes: [
                    BridgeAnimatorAxis(
                        tag: axis.tag, value: BridgeScalar.static_(axis.face)),
                  ])
                ]),
                when: isText,
                name: 'Animate text',
              ),
            ),
        ]);
      }),
    MenuEntry.divider(),
    for (final preset in TextAnimationPreset.values)
      MenuEntry(
        preset.title,
        comp == null
            ? null
            : onSelection(
                app,
                ui,
                (entry) => addTextPreset(
                    entry.layer, preset, onClock(comp, entry.layer), ui.playheadFrame.value),
                when: isText,
                name: preset.title,
              ),
      ),
  ];
}

/// Animations that follow the spoken words. Only a caption hands words in, so
/// these are offered on caption layers alone.
enum CaptionAnimationPreset {
  highlightWord,
  karaoke,
  popWordsIn,
  reveal,
  boxWord;

  String get title => switch (this) {
        highlightWord => l10n.textPresetHighlightWord,
        karaoke => l10n.textPresetKaraoke,
        popWordsIn => l10n.textPresetPopWordsIn,
        reveal => l10n.captionStyleReveal,
        boxWord => l10n.textPresetBoxWord,
      };
}

/// The animator [preset] adds. Nothing is keyed: the words' own times move it.
BridgeTextAnimator captionPresetAnimator(CaptionAnimationPreset preset) {
  final fresh = freshTextAnimator(preset.title);
  BridgeRangeSelector follow(
    BridgeSelectorMode mode,
    BridgeSelectorBasis basis, {
    BridgeSelectorShape shape = BridgeSelectorShape.smooth,
    double ease = 0.08,
  }) =>
      selectorWith(fresh.selector,
          mode: mode, basis: basis, shape: shape, ease: ease);
  // A white fill offset this way comes out a warm yellow.
  const tint = (
    BridgeScalar.static_(0),
    BridgeScalar.static_(-0.2),
    BridgeScalar.static_(-0.9),
  );
  const words = BridgeSelectorBasis.words;
  return switch (preset) {
    CaptionAnimationPreset.highlightWord => animatorWith(fresh,
        selector: follow(BridgeSelectorMode.current, words),
        fillR: tint.$1,
        fillG: tint.$2,
        fillB: tint.$3),
    CaptionAnimationPreset.karaoke => animatorWith(fresh,
        selector: follow(
            BridgeSelectorMode.said, BridgeSelectorBasis.characters,
            ease: 0.04),
        fillR: tint.$1,
        fillG: tint.$2,
        fillB: tint.$3),
    CaptionAnimationPreset.reveal => animatorWith(fresh,
        selector: follow(BridgeSelectorMode.unsaid, words, ease: 0.04),
        opacity: const BridgeScalar.static_(0)),
    CaptionAnimationPreset.popWordsIn => animatorWith(fresh,
        selector: follow(BridgeSelectorMode.unsaid, words,
            shape: BridgeSelectorShape.bounce, ease: 0.18),
        scaleX: const BridgeScalar.static_(0),
        scaleY: const BridgeScalar.static_(0),
        opacity: const BridgeScalar.static_(0)),
    // The word darkens on its box, so it reads on the yellow.
    CaptionAnimationPreset.boxWord => animatorWith(fresh,
        selector: follow(BridgeSelectorMode.current, words),
        boxOpacity: const BridgeScalar.static_(100),
        fillR: const BridgeScalar.static_(-0.9),
        fillG: const BridgeScalar.static_(-0.9),
        fillB: const BridgeScalar.static_(-0.9)),
  };
}

List<MenuEntry> captionPresetRows(LumitState app, LumitUiState ui) {
  bool isText(BridgeLayerEntry entry) => entry.info.textSource != null;
  return [
    for (final preset in CaptionAnimationPreset.values)
      MenuEntry(
        preset.title,
        onSelection(
          app,
          ui,
          (entry) => addTextAnimator(entry.layer,
              adding: [captionPresetAnimator(preset)]),
          when: isText,
          name: preset.title,
        ),
      ),
  ];
}

/// [scalar] played backwards: the same key times, the values the other way
/// round, each side's ease with them. Unkeyed comes back as it was.
BridgeScalar reversedScalar(BridgeScalar scalar) {
  if (scalar is! BridgeScalar_Keyframed) return scalar;
  final keys = scalar.field0;
  final n = keys.length;
  return BridgeScalar.keyframed([
    for (var i = 0; i < n; i++)
      if (turnedSides(keys[n - 1 - i], i < n - 1 ? keys[n - 2 - i] : null,
              i > 0 ? keys[n - i] : null)
          case (final into, final out))
      BridgeKeyframe(
        time: keys[i].time,
        value: keys[n - 1 - i].value,
        interpIn: into,
        interpOut: out,
      ),
  ]);
}

BridgeTextAnimator reversedAnimator(BridgeTextAnimator a) {
  // A selector's timing (Delay, its ease, the bounce) plays the same way
  // backwards; its range and amounts run the other way round.
  BridgeRangeSelector sel(BridgeRangeSelector s) => selectorWith(s,
      start: reversedScalar(s.start),
      end: reversedScalar(s.end),
      offset: reversedScalar(s.offset),
      radius: reversedScalar(s.radius),
      easeHigh: reversedScalar(s.easeHigh),
      easeLow: reversedScalar(s.easeLow),
      amount: reversedScalar(s.amount),
      minAmount: reversedScalar(s.minAmount),
      maxAmount: reversedScalar(s.maxAmount),
      wiggles: reversedScalar(s.wiggles),
      correlation: reversedScalar(s.correlation));
  return animatorWith(animatorMapped(a, reversedScalar),
      selector: sel(a.selector),
      selectors: [for (final s in a.selectors) sel(s)]);
}
