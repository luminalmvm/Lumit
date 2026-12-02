// How the chrome moves (docs/15-DESIGN.md §8).
//
// In plain terms: every animation in the interface has a name here, and the
// name answers two questions. Which shape is drawn, because Studio and
// Lantern do not move alike any more than they look alike. And how much motion
// the user asked for in Settings, because Full, Minimal and None are decided
// one animation at a time rather than by scaling everything down together.
//
// Nothing outside this file states a duration or a curve for chrome. A widget
// asks the theme scope for `motion` and reads the entry it needs, so a new
// animation the setting cannot reach has to be written on purpose.
//
// **What the three levels keep.** Full plays everything. Minimal keeps the
// motion that says something, where a row went or that a menu opened, as a
// 50ms fade or slide, and drops the motion that is only manner: nothing rises,
// grows, overshoots or trails. What is on a menu is there with the menu.
// None plays nothing, and a widget given a still spec does not mount a
// controller at all.
//
// **What no level drops.** The light a pressable thing takes under the
// pointer. It is what says the thing can be pressed, so it is a state and not
// a manner: Minimal fades it in 50ms and None shows it at once. Only the
// swell that goes with it at Full is motion.
//
// **What the two shapes change.** Studio is quick and quiet. Lantern's cards are soft, so things grow from where they
// came, take the whole 150ms budget and land with a small overshoot.

import 'package:flutter/animation.dart';

import 'theme.dart';

class MotionSpec {
  final Duration duration;
  final Curve curve;

  const MotionSpec(this.duration, [this.curve = Curves.easeOutCubic]);

  static const still = MotionSpec(Duration.zero, Curves.linear);

  bool get isStill => duration == Duration.zero;

  MotionSpec get exit =>
      isStill ? still : MotionSpec(duration * 0.6, Curves.easeOut);
}

const Duration _ms50 = Duration(milliseconds: 50);
const Duration _ms60 = Duration(milliseconds: 60);
const Duration _ms80 = Duration(milliseconds: 80);
const Duration _ms90 = Duration(milliseconds: 90);
const Duration _ms100 = Duration(milliseconds: 100);
const Duration _ms110 = Duration(milliseconds: 110);
const Duration _ms120 = Duration(milliseconds: 120);
const Duration _ms130 = Duration(milliseconds: 130);
const Duration _ms140 = Duration(milliseconds: 140);
const Duration _ms150 = Duration(milliseconds: 150);
const Duration _ms180 = Duration(milliseconds: 180);
const Duration _ms200 = Duration(milliseconds: 200);
const Duration _ms220 = Duration(milliseconds: 220);
const Duration _ms280 = Duration(milliseconds: 280);
const Duration _ms240 = Duration(milliseconds: 240);
const Duration _ms320 = Duration(milliseconds: 320);
const Duration _ms560 = Duration(milliseconds: 560);
const Duration _ms680 = Duration(milliseconds: 680);
const Duration _ms1600 = Duration(milliseconds: 1600);
const Duration _ms2000 = Duration(milliseconds: 2000);
const Duration _ms2600 = Duration(milliseconds: 2600);
const Duration _ms3000 = Duration(milliseconds: 3000);

const Curve _out = Curves.easeOutCubic;

const Curve _glide = Cubic(0.22, 1, 0.36, 1);

const Curve _leave = Cubic(0.4, 0, 1, 1);

/// Landing a little past the mark and coming back, once. About a twentieth of
/// the distance, so half a row dropped lands under a pixel long.
const Curve _land = Cubic(0.3, 1.4, 0.6, 1.0);

/// Lantern's landing, nearer a tenth.
const Curve _landSoft = Cubic(0.3, 1.6, 0.6, 1.0);

/// Lantern's swell: out past its size by about a third and back, once. More
/// than a landing, because a swell travels a pixel or three and a twentieth
/// of that is nothing anyone sees. Studio's swell has no spring at all: it is
/// on things hovered tens of times a day, and Studio is quick and quiet.
const Curve _springSoft = Cubic(0.3, 2.2, 0.5, 1.0);

class Motion {
  final ThemeShape shape;
  final AnimationLevel level;

  /// A fill coming up under the pointer, and leaving after it. Leaving is the
  /// slower of the two, so a pointer crossing a bar leaves a short trail.
  final MotionSpec hoverIn;
  final MotionSpec hoverOut;

  /// A menu row's highlight leaving. It always arrives at once: a menu is
  /// read by where the highlight is, and that may not lag the pointer.
  final MotionSpec rowTrail;

  /// A small thing that can be pressed swelling under the pointer: a
  /// scrollbar's thumb, a readout that opens something. The scale is the size
  /// it swells to. The light that comes with it is [hoverIn], which every
  /// level keeps, so what can be pressed still says so with motion off.
  final MotionSpec swell;
  final double swellScale;

  /// A list carried to where a notch of the wheel lands it, where it used to
  /// be there at once. Full only: it is how the list travels, not where it
  /// went, and at 50ms there is nothing left of it to see.
  final MotionSpec scroll;

  /// A zoom flying to its new magnification, in the Viewer and the Timelines.
  /// Full only, as [scroll] is, since it is how the view travels.
  final MotionSpec zoom;

  final MotionSpec mark;

  final MotionSpec slide;
  final Curve slideLead;

  final MotionSpec pop;
  final double popScale;

  final MotionSpec toggle;

  /// A menu, dropdown or picker opening. A rise is where the thing starts, in
  /// pixels below its rest, so a negative one drops into place from above:
  /// a menu comes down from the control that opened it. The scale is the size
  /// it starts at.
  final MotionSpec popup;
  final double popupRise;
  final double popupScale;

  /// What is on a menu or a dialogue, following its surface in: the surface
  /// is there first and its rows come up a beat behind. Menus open dozens of
  /// times an hour and are read by their rows, so the beat is short and only
  /// Lantern's soft cards clear from a blur, and only slightly. The rise is as
  /// a popup's, the blur is the sigma it starts at.
  final MotionSpec content;
  final double contentRise;
  final double contentBlur;

  /// A submenu flying out beside its row. Opacity only at every level, since
  /// the menu's hover guard measures the flyout where it stands.
  final MotionSpec flyout;

  final MotionSpec tooltip;
  final double tooltipRise;

  final MotionSpec modal;
  final double modalRise;
  final double modalScale;
  final MotionSpec scrim;

  final MotionSpec makeWay;

  final MotionSpec makeRoom;

  final MotionSpec toast;
  final MotionSpec toastExit;
  final double toastRise;
  final double toastSweep;

  final MotionSpec lift;

  final MotionSpec settle;

  final MotionSpec dropZone;

  final MotionSpec sheen;

  final MotionSpec ripple;

  final MotionSpec reveal;
  final double revealRise;

  final MotionSpec swap;
  final MotionSpec glyph;

  /// The guided tour going from one step to the next: the hole crossing the
  /// window and the card going with it. Much the longest movement,
  /// because it carries the eye from one panel to another and a cut that far
  /// loses it. Full only: at Minimal and None the next step is simply there.
  final MotionSpec tour;

  /// Wires drawn into a tie on a graph canvas, or let out of one. Longer than
  /// a settle, since a wire may travel a long way to its place.
  final MotionSpec tie;

  final MotionSpec digit;
  final double digitRise;
  final double digitScale;

  final MotionSpec check;

  final MotionSpec shake;
  final double shakeReach;

  final MotionSpec loop;

  final double lean;
  final double leanDamp;

  const Motion._({
    required this.shape,
    required this.level,
    required this.hoverIn,
    required this.hoverOut,
    required this.rowTrail,
    required this.swell,
    required this.swellScale,
    required this.scroll,
    required this.zoom,
    required this.mark,
    required this.slide,
    required this.slideLead,
    required this.pop,
    required this.popScale,
    required this.toggle,
    required this.popup,
    required this.popupRise,
    required this.popupScale,
    required this.content,
    required this.contentRise,
    required this.contentBlur,
    required this.flyout,
    required this.tooltip,
    required this.tooltipRise,
    required this.modal,
    required this.modalRise,
    required this.modalScale,
    required this.scrim,
    required this.makeWay,
    required this.makeRoom,
    required this.toast,
    required this.toastExit,
    required this.toastRise,
    required this.toastSweep,
    required this.lift,
    required this.settle,
    required this.dropZone,
    required this.sheen,
    required this.ripple,
    required this.reveal,
    required this.revealRise,
    required this.swap,
    required this.glyph,
    required this.tour,
    required this.tie,
    required this.digit,
    required this.digitRise,
    required this.digitScale,
    required this.check,
    required this.shake,
    required this.shakeReach,
    required this.loop,
    required this.lean,
    required this.leanDamp,
  });

  bool get isStill => level == AnimationLevel.none;

  /// Whether a row being reordered is carried: it rides the pointer and the
  /// rows it passes step out of its way. Where it is not, the rows stay put
  /// and a line marks the place a drop would take, which says the same thing
  /// without anything travelling.
  bool get carries => level == AnimationLevel.all;

  bool get leaves => level == AnimationLevel.all;

  static final List<Motion?> _table = List<Motion?>.filled(
      ThemeShape.values.length * AnimationLevel.values.length, null);

  static Motion of(ThemeShape shape, AnimationLevel level) =>
      _table[shape.index * AnimationLevel.values.length + level.index] ??=
          switch (level) {
        AnimationLevel.none => _none(shape),
        AnimationLevel.minimal => _minimal(shape),
        AnimationLevel.all => switch (shape) {
            ThemeShape.studio => _studio,
            ThemeShape.lantern => _lantern,
          },
      };

  static Motion _none(ThemeShape shape) => Motion._(
        shape: shape,
        level: AnimationLevel.none,
        hoverIn: MotionSpec.still,
        hoverOut: MotionSpec.still,
        rowTrail: MotionSpec.still,
        swell: MotionSpec.still,
        swellScale: 1,
        scroll: MotionSpec.still,
        zoom: MotionSpec.still,
        mark: MotionSpec.still,
        slide: MotionSpec.still,
        slideLead: Curves.linear,
        pop: MotionSpec.still,
        popScale: 1,
        toggle: MotionSpec.still,
        popup: MotionSpec.still,
        popupRise: 0,
        popupScale: 1,
        content: MotionSpec.still,
        contentRise: 0,
        contentBlur: 0,
        flyout: MotionSpec.still,
        tooltip: MotionSpec.still,
        tooltipRise: 0,
        modal: MotionSpec.still,
        modalRise: 0,
        modalScale: 1,
        scrim: MotionSpec.still,
        makeWay: MotionSpec.still,
        makeRoom: MotionSpec.still,
        toast: MotionSpec.still,
        toastExit: MotionSpec.still,
        toastRise: 0,
        toastSweep: 0,
        lift: MotionSpec.still,
        settle: MotionSpec.still,
        dropZone: MotionSpec.still,
        sheen: MotionSpec.still,
        ripple: MotionSpec.still,
        reveal: MotionSpec.still,
        revealRise: 0,
        swap: MotionSpec.still,
        glyph: MotionSpec.still,
        tour: MotionSpec.still,
        tie: MotionSpec.still,
        digit: MotionSpec.still,
        digitRise: 0,
        digitScale: 1,
        check: MotionSpec.still,
        shake: MotionSpec.still,
        shakeReach: 0,
        loop: MotionSpec.still,
        lean: 0,
        leanDamp: 1,
      );

  /// Minimal is the same under every shape: what is left is too short to
  /// carry a manner. A 50ms fade or slide where the motion says something,
  /// and nothing where it only decorates.
  static Motion _minimal(ThemeShape shape) {
    const snap = MotionSpec(_ms50, Curves.easeOut);
    return Motion._(
      shape: shape,
      level: AnimationLevel.minimal,
      hoverIn: snap,
      hoverOut: snap,
      rowTrail: MotionSpec.still,
      swell: MotionSpec.still,
      swellScale: 1,
      scroll: MotionSpec.still,
      zoom: MotionSpec.still,
      mark: snap,
      slide: snap,
      slideLead: Curves.easeOut,
      pop: MotionSpec.still,
      popScale: 1,
      toggle: snap,
      popup: snap,
      popupRise: 0,
      popupScale: 1,
      content: MotionSpec.still,
      contentRise: 0,
      contentBlur: 0,
      flyout: MotionSpec.still,
      tooltip: MotionSpec.still,
      tooltipRise: 0,
      modal: snap,
      modalRise: 0,
      modalScale: 1,
      scrim: snap,
      // Nothing is carried at this level (see [carries]), so there is nothing
      // to make way for and nothing to land.
      makeWay: MotionSpec.still,
      makeRoom: snap,
      toast: snap,
      toastExit: snap,
      toastRise: 0,
      toastSweep: 0,
      lift: MotionSpec.still,
      settle: MotionSpec.still,
      dropZone: snap,
      sheen: MotionSpec.still,
      ripple: MotionSpec.still,
      reveal: MotionSpec.still,
      revealRise: 0,
      swap: snap,
      glyph: MotionSpec.still,
      tour: MotionSpec.still,
      tie: snap,
      digit: MotionSpec.still,
      digitRise: 0,
      digitScale: 1,
      check: MotionSpec.still,
      shake: MotionSpec.still,
      shakeReach: 0,
      loop: MotionSpec.still,
      lean: 0,
      leanDamp: 1,
    );
  }

  static const Motion _studio = Motion._(
    shape: ThemeShape.studio,
    level: AnimationLevel.all,
    hoverIn: MotionSpec(_ms60, _out),
    hoverOut: MotionSpec(_ms140, _out),
    rowTrail: MotionSpec(_ms90, Curves.easeOut),
    swell: MotionSpec(_ms120, _out),
    swellScale: 1.06,
    scroll: MotionSpec(_ms140, _out),
    zoom: MotionSpec(_ms120, _out),
    mark: MotionSpec(_ms120, _out),
    slide: MotionSpec(_ms200, _glide),
    slideLead: _glide,
    pop: MotionSpec(_ms110, _out),
    popScale: 0.5,
    toggle: MotionSpec(_ms120, _out),
    popup: MotionSpec(_ms110, _out),
    popupRise: -4,
    popupScale: 0.98,
    content: MotionSpec(_ms120, _out),
    contentRise: 3,
    contentBlur: 0,
    flyout: MotionSpec(_ms80, Curves.easeOut),
    tooltip: MotionSpec(_ms90, Curves.easeOut),
    tooltipRise: -2,
    modal: MotionSpec(_ms150, _out),
    modalRise: 8,
    modalScale: 0.985,
    scrim: MotionSpec(_ms150, Curves.easeOut),
    makeWay: MotionSpec(_ms130, _out),
    makeRoom: MotionSpec(_ms130, _out),
    toast: MotionSpec(_ms200, _out),
    toastExit: MotionSpec(_ms180, _leave),
    toastRise: 24,
    toastSweep: 60,
    lift: MotionSpec(_ms90, Curves.easeOut),
    settle: MotionSpec(_ms150, _land),
    dropZone: MotionSpec(_ms100, _out),
    sheen: MotionSpec(_ms2600, Curves.linear),
    ripple: MotionSpec(_ms560, _glide),
    reveal: MotionSpec(_ms120, _out),
    revealRise: 4,
    swap: MotionSpec(_ms150, Curves.easeOut),
    glyph: MotionSpec(_ms180, _out),
    tour: MotionSpec(_ms280, Curves.easeInOutCubic),
    tie: MotionSpec(_ms220, _land),
    digit: MotionSpec(_ms150, _out),
    digitRise: 0.34,
    digitScale: 0.86,
    check: MotionSpec(_ms140, _out),
    shake: MotionSpec(_ms240, Curves.linear),
    shakeReach: 4,
    loop: MotionSpec(_ms1600, Curves.linear),
    lean: 0.05,
    leanDamp: 1,
  );

  static const Motion _lantern = Motion._(
    shape: ThemeShape.lantern,
    level: AnimationLevel.all,
    hoverIn: MotionSpec(_ms90, _out),
    hoverOut: MotionSpec(_ms150, _out),
    rowTrail: MotionSpec(_ms110, Curves.easeOut),
    swell: MotionSpec(_ms220, _springSoft),
    swellScale: 1.08,
    scroll: MotionSpec(_ms180, _out),
    zoom: MotionSpec(_ms150, _out),
    mark: MotionSpec(_ms150, _out),
    slide: MotionSpec(_ms200, _out),
    slideLead: _glide,
    pop: MotionSpec(_ms140, _landSoft),
    popScale: 0.4,
    toggle: MotionSpec(_ms150, _landSoft),
    popup: MotionSpec(_ms140, _out),
    popupRise: -2,
    popupScale: 0.96,
    content: MotionSpec(_ms220, _out),
    contentRise: 4,
    contentBlur: 2,
    flyout: MotionSpec(_ms100, Curves.easeOut),
    tooltip: MotionSpec(_ms110, Curves.easeOut),
    tooltipRise: -3,
    modal: MotionSpec(_ms150, _out),
    modalRise: 0,
    modalScale: 0.96,
    scrim: MotionSpec(_ms150, Curves.easeOut),
    makeWay: MotionSpec(_ms150, _out),
    makeRoom: MotionSpec(_ms180, _land),
    toast: MotionSpec(_ms280, _land),
    toastExit: MotionSpec(_ms220, _leave),
    toastRise: 24,
    toastSweep: 60,
    lift: MotionSpec(_ms110, Curves.easeOut),
    settle: MotionSpec(_ms150, _landSoft),
    dropZone: MotionSpec(_ms130, _out),
    sheen: MotionSpec(_ms3000, Curves.linear),
    ripple: MotionSpec(_ms680, _glide),
    reveal: MotionSpec(_ms150, _out),
    revealRise: 6,
    swap: MotionSpec(_ms150, Curves.easeOut),
    glyph: MotionSpec(_ms240, _landSoft),
    tour: MotionSpec(_ms320, Curves.easeInOutCubic),
    tie: MotionSpec(_ms280, _landSoft),
    digit: MotionSpec(_ms220, _landSoft),
    digitRise: 0.42,
    digitScale: 0.72,
    check: MotionSpec(_ms200, _out),
    shake: MotionSpec(_ms280, Curves.linear),
    shakeReach: 5,
    loop: MotionSpec(_ms2000, Curves.linear),
    lean: 0.09,
    leanDamp: 0.55,
  );
}
