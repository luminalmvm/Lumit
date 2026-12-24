// Lumit's icons, as the rest of the app still asks for them: a [LumitIcon]
// enum with a size and a colour.
//
// **What it draws is now Lumit's own set** (docs/15-DESIGN.md §5):
// every member that has a glyph in `lumit_icons.dart` renders that glyph
// through [glyph.LumitIcon], exactly as a call site of the new set would. The
// enum stays so the twenty-odd call sites need not change while the panels are
// rebuilt one at a time — it is a name for a glyph, no longer a lookup into a
// second icon family.
//
// **The set owes nothing now**: the deep tools (puppet, roto, vertex, camera
// navigation), the star and solid marks, the label tag, the snap magnet, tone
// map, the node panel's mark and the filled key were the last stand-ins, and
// each is drawn. Iconoir is gone from the app with them.
// One mark stays painter-drawn on purpose, the zoom slider's hills, and it
// says below why a glyph would be the worse drawing.

import 'package:flutter/widgets.dart';

// Prefixed: the widget that draws one glyph of the new set is also called
// `LumitIcon`, and the enum below owns that name here.
import '../theme/theme.dart' show LumitTheme;
import '../widgets/controls/motion.dart' show ToggleGlyph;
import 'icon_style.dart';
import 'lumit_icon.dart' as glyph;
import 'lumit_icons.dart';

enum LumitIcon {
  pointer,
  move,
  rectangle,
  ellipse,

  /// The star shape tool: five points against [polygon]'s five flat sides.
  /// The two tools sit beside each other, so the count is what tells them
  /// apart.
  star,
  pen,
  play,
  pause,
  lock,
  unlock,
  link,
  unlink,
  folder,
  film,
  graphCurve,
  timelineBars,

  /// The node panel's mark: two boxes and the wire between them. The set's
  /// other graph glyphs are its *actions* (auto-wire, heal, frame all); this
  /// one is the panel.
  nodes,
  footage,
  comp,

  /// A sound file in the Project panel — the set's own speaker-with-waves,
  /// which is a *file* mark, not the layer switch [audio] draws.
  audioFile,

  /// The Project panel's bottom-bar controls: bring a file in, and make a
  /// composition. Both carry the plus the mockup gives a "new this" button.
  import,
  newComposition,

  /// A Solid: a swatch — a frame with one flat block in it. Deliberately not
  /// `Still`, which is a photograph in a frame and would say "an image file"
  /// over a layer that is one flat colour.
  ///
  /// An Adjustment layer used to share this mark; it has its own now
  /// ([adjustment]).
  solid,
  sequence,
  text,
  camera,

  /// The still camera on the Ctrl+Space console's snapshot button —
  /// a *photo*, distinct from [camera], which is the camera layer.
  snapshot,
  eye,
  eyeClosed,
  audio,
  mute,
  prevKeyframe,
  nextKeyframe,
  keyframeAdd,
  keyframe,

  /// A filled keyframe diamond: [keyframe]'s shape, filled. §5 bans a filled
  /// twin of an outlined idea as a *second meaning*; this is one meaning in a
  /// second state, and the Timeline draws the pair side by side.
  keyframeFilled,
  stopwatch,

  /// The render-time measuring switch: an hourglass. [stopwatch] is the mark
  /// that starts a property animating, and the two stand a few rows apart.
  renderTime,
  twirlClosed,
  twirlOpen,

  /// Collapse transformations / continuously rasterise: two arrows closing on
  /// one line. The set's `Collapse` is the twirl triangle [twirlOpen] draws,
  /// which is a different switch entirely, so this has a glyph of its own.
  collapse,
  flow,
  cube3d,

  magnet,
  eyedropper,
  reset,
  motionBlur,

  /// The effects mark: the layer switch, the Effect controls' empty states and
  /// its header. All of them mean "effects", so all of them draw the set's
  /// `Effects switch`. The set's `Add effect` is a bare plus and belongs on a
  /// button that adds one, which is a different call and not this member.
  fx,

  label,

  /// Shy: hide-from-the-layer-list, and the master filter that honours it.
  shy,

  shyHidden,

  /// The solo switch's on state; [ellipse] is its off.
  circleFilled,

  /// A Null layer: an empty square crossed corner to corner, the mark After
  /// Effects puts on a null.
  nullLayer,
  particles,
  smoke,
  cloud,

  /// A landscape — two hills under a sky — drawn small at one end of the
  /// Timeline's zoom slider and large at the other, the pair After Effects puts
  /// on its own zoom slider (owner, 2026-08-06). One shape at two sizes says
  /// "less of this / more of this" without needing a word.
  ///
  /// **Painter-drawn on purpose** (docs/15 §5 allows it): the small end wants
  /// to be well under 16px, and a stroked glyph below 16px puts its 1.5-unit
  /// stroke on less than a whole pixel — the crunch a magnifying glass at 13px
  /// showed. A filled shape has no stroke to lose, so it stays clean at any
  /// size the bar has room for.
  zoomExtent,

  zoomIn,

  rotate,

  /// The anchor-point tool: a crosshair in a ring, the same mark the Viewer
  /// draws a layer's origin with.
  anchorPoint,
  razor,

  roundedRectangle,
  polygon,

  /// The 3D shapes the toolbar and Layer > New make. A cube wears [cube3d].
  sphere,
  cylinder,
  cone,
  torus,
  plane,
  pyramid,

  /// The pen group's vertex tools: one curve with a vertex on it, and then a
  /// plus, a minus, or the pair of tangent handles the convert puts there.
  vertexAdd,
  vertexDelete,
  vertexConvert,

  /// Mask feather: a hard edge inside a soft one. The set's `Mask` is the mask
  /// *tool* — a frame with a shape in it — and feather is about the edge alone,
  /// so it drops the frame.
  maskFeather,

  textVertical,

  textAlignLeft,
  textAlignCentre,
  textAlignRight,
  textAlignTop,
  textAlignMiddle,
  textAlignBottom,
  textJustify,
  textFauxBold,
  textFauxItalic,
  textAllCaps,
  textSmallCaps,
  textSuperscript,
  textSubscript,
  brush,

  /// The paint group's other tools, and the roto pair. The set's `Paint` is
  /// the brush alone; these four are a stamp, an eraser, the brush over a
  /// dashed selection, and an edge with hair coming off it.
  cloneStamp,
  eraser,
  rotoBrush,
  refineEdge,

  puppetPin,
  puppetStarch,
  puppetOverlap,
  puppetBend,

  /// The camera navigation tools: a body with a ring round it, the four ways
  /// in the plane, and a view cone with an arrow down its axis. The set's
  /// `Camera` is the camera *layer*, which is none of those.
  cameraOrbit,
  cameraPan,
  cameraDolly,

  localAxes,
  worldAxes,
  viewAxes,

  /// The Viewer bar's layer-controls switch: a box with a handle on
  /// each corner — the mark it governs, drawn small.
  wireframe,

  cachedFrames,

  aperture,

  /// The Viewer bar's tone-map switch: the transfer curve against the
  /// dashed line of doing nothing. The gap between them is the whole of what
  /// the switch is for — the values above 1 an ordinary display cannot show.
  toneMap,

  checkerboard,

  /// The Viewer bar's grid-and-guides menu: a wire lattice. It is
  /// deliberately the mark [checkerboard] declined — an overlay grid is
  /// outlined cells, where the transparency board is filled squares in
  /// alternation. The two sit beside each other on the bar and must not read as
  /// the same switch twice.
  grid,

  channels,

  /// A matte: a shape cut out of a square. The channel picker's alpha face —
  /// alpha is not a colour, so it gets a mark rather than a tint.
  matte,

  toStart,
  previousFrame,
  nextFrame,
  toEnd,

  /// The deck's loop-mode mark: two arrows chasing round, and two passing
  /// each other for there and back.
  loop,
  pingPong,
  playOnce,

  /// An Adjustment layer: the set's half-filled circle, the mark for "this
  /// changes what is under it". It had been drawn as [solid], because the set
  /// was read as owing a drawing here — but the drawing was already in the
  /// set, unused, and a solid colour is not what an adjustment layer is.
  adjustment,
}

/// The size an icon draws at (15-DESIGN §5: 16px for panels, 20px for the
/// transport).
///
/// **These are not free numbers.** A glyph is drawn on a grid with a 1.5-unit
/// stroke, so on a 24-unit grid the stroke's width on screen is
/// `size / 24 * 1.5` — at 16 that is exactly one pixel at 100% display
/// scaling, and at 20 it is 1.25. The panel icons had been drawn at 10–13,
/// where the stroke comes to 0.63–0.81 of a pixel: there is no such pixel, so
/// the renderer spreads each line across two of them at partial strength and
/// the whole set reads as smeared and unevenly weighted. That is the "crunch",
/// and no amount of anti-aliasing fixes it — anti-aliasing is what is *doing*
/// it. The cure is drawing at a size whose stroke a pixel can hold. Lumit's own
/// set is drawn on a 16-unit grid instead, which is why this is the default.
///
/// **It is a default, not a law**: a panel whose approved mockup computes a
/// smaller glyph renders it at the mockup's size and passes that size here —
/// the Project panel's 13 in a row and 14 on its bottom bar. The stroke
/// softens a little there, and that is the mockups' own look.
const double iconSize = 16;
const double iconSizeTransport = 20;

/// The grid the painter-drawn mark below is laid out on.
const double _iconGridUnits = 24;

Widget lumitIcon(LumitIcon icon, {required double size, required Color color}) {
  final own = _ownGlyph(icon);
  if (own != null) return glyph.LumitIcon(own, size: size, colour: color);
  if (IconStyle.own(icon.name) case final svg?) {
    return glyph.LumitIcon(svg, size: size, colour: color);
  }
  return CustomPaint(
    size: Size.square(size),
    painter: ZoomExtentPainter(color),
  );
}

Widget lumitToggle(LumitIcon icon,
    {bool? on, required double size, required Color color}) {
  final own = _ownGlyph(icon);
  return own == null
      ? lumitIcon(icon, size: size, color: color)
      : ToggleGlyph(own, on: on, size: size, colour: color);
}

String? glyphOf(LumitIcon icon) => _ownGlyph(icon);

bool iconKeepsColours(LumitIcon icon, LumitTheme t) =>
    switch (_ownGlyph(icon)) {
      final own? => IconStyle.keepsColours(IconStyle.resolve(own, t)),
      null => IconStyle.keepsColours(IconStyle.own(icon.name) ?? ''),
    };

String? _ownGlyph(LumitIcon icon) => switch (icon) {
      LumitIcon.pointer => LumitIcons.select,
      LumitIcon.move => LumitIcons.pan,
      LumitIcon.zoomIn => LumitIcons.zoom,
      LumitIcon.rectangle => LumitIcons.rectangle,
      LumitIcon.ellipse => LumitIcons.ellipse,
      LumitIcon.polygon => LumitIcons.polygon,
      LumitIcon.sphere => LumitIcons.sphere,
      LumitIcon.cylinder => LumitIcons.cylinder,
      LumitIcon.cone => LumitIcons.cone,
      LumitIcon.torus => LumitIcons.torus,
      LumitIcon.plane => LumitIcons.plane,
      LumitIcon.pyramid => LumitIcons.pyramid,
      LumitIcon.pen => LumitIcons.pen,
      LumitIcon.text => LumitIcons.text,
      LumitIcon.razor => LumitIcons.razor,
      LumitIcon.anchorPoint => LumitIcons.anchor,
      LumitIcon.camera => LumitIcons.camera,
      LumitIcon.brush => LumitIcons.paint,
      LumitIcon.eyedropper => LumitIcons.eyedropper,
      LumitIcon.eye => LumitIcons.visible,
      LumitIcon.eyeClosed => LumitIcons.hidden,
      LumitIcon.audio => LumitIcons.audio,
      LumitIcon.mute => LumitIcons.muted,
      LumitIcon.circleFilled => LumitIcons.solo,
      LumitIcon.lock => LumitIcons.lock,
      LumitIcon.unlock => LumitIcons.unlocked,
      LumitIcon.shy => LumitIcons.shy,
      LumitIcon.shyHidden => LumitIcons.shyOn,
      LumitIcon.motionBlur => LumitIcons.motionBlur,
      LumitIcon.flow => LumitIcons.flow,
      LumitIcon.cube3d => LumitIcons.threeD,
      LumitIcon.matte => LumitIcons.matte,
      // The twirl: shut points the way it will open, open points down.
      LumitIcon.twirlClosed => LumitIcons.expand,
      LumitIcon.twirlOpen => LumitIcons.collapse,
      LumitIcon.play => LumitIcons.play,
      LumitIcon.pause => LumitIcons.pause,
      LumitIcon.toStart => LumitIcons.toStart,
      LumitIcon.previousFrame => LumitIcons.previousFrame,
      LumitIcon.nextFrame => LumitIcons.nextFrame,
      LumitIcon.toEnd => LumitIcons.toEnd,
      LumitIcon.loop => LumitIcons.loop,
      LumitIcon.pingPong => LumitIcons.pingPong,
      LumitIcon.playOnce => LumitIcons.playOnce,
      LumitIcon.timelineBars => LumitIcons.layers,
      LumitIcon.graphCurve => LumitIcons.scopes,
      LumitIcon.stopwatch => LumitIcons.stopwatch,
      LumitIcon.renderTime => LumitIcons.renderTime,
      LumitIcon.fx => LumitIcons.effectsSwitch,
      LumitIcon.prevKeyframe => LumitIcons.previousKey,
      LumitIcon.nextKeyframe => LumitIcons.nextKey,
      LumitIcon.keyframeAdd => LumitIcons.addKey,
      LumitIcon.keyframe => LumitIcons.animated,
      LumitIcon.reset => LumitIcons.reset,
      LumitIcon.link => LumitIcons.link,
      LumitIcon.unlink => LumitIcons.unlink,
      LumitIcon.checkerboard => LumitIcons.transparency,
      LumitIcon.grid => LumitIcons.grid,
      LumitIcon.channels => LumitIcons.channels,
      LumitIcon.aperture => LumitIcons.exposure,
      LumitIcon.snapshot => LumitIcons.snapshot,
      LumitIcon.folder => LumitIcons.folder,
      LumitIcon.comp => LumitIcons.composition,
      LumitIcon.audioFile => LumitIcons.audioFile,
      LumitIcon.import => LumitIcons.import,
      LumitIcon.newComposition => LumitIcons.newComposition,
      LumitIcon.footage || LumitIcon.film => LumitIcons.footage,
      LumitIcon.sequence => LumitIcons.sequence,
      LumitIcon.adjustment => LumitIcons.adjustment,
      LumitIcon.solid => LumitIcons.solid,
      LumitIcon.nodes => LumitIcons.nodes,
      LumitIcon.star => LumitIcons.star,
      LumitIcon.rotate => LumitIcons.rotate,
      LumitIcon.textVertical => LumitIcons.verticalType,
      LumitIcon.textAlignLeft => LumitIcons.alignLeft,
      LumitIcon.textAlignCentre => LumitIcons.alignCentre,
      LumitIcon.textAlignRight => LumitIcons.alignRight,
      LumitIcon.textAlignTop => LumitIcons.alignEdgeTop,
      LumitIcon.textAlignMiddle => LumitIcons.alignEdgeMiddle,
      LumitIcon.textAlignBottom => LumitIcons.alignEdgeBottom,
      LumitIcon.textJustify => LumitIcons.justify,
      LumitIcon.textFauxBold => LumitIcons.fauxBold,
      LumitIcon.textFauxItalic => LumitIcons.fauxItalic,
      LumitIcon.textAllCaps => LumitIcons.allCaps,
      LumitIcon.textSmallCaps => LumitIcons.smallCaps,
      LumitIcon.textSuperscript => LumitIcons.superscript,
      LumitIcon.textSubscript => LumitIcons.subscript,
      LumitIcon.vertexAdd => LumitIcons.vertexAdd,
      LumitIcon.vertexDelete => LumitIcons.vertexDelete,
      LumitIcon.vertexConvert => LumitIcons.vertexConvert,
      LumitIcon.maskFeather => LumitIcons.maskFeather,
      LumitIcon.cloneStamp => LumitIcons.cloneStamp,
      LumitIcon.eraser => LumitIcons.eraser,
      LumitIcon.rotoBrush => LumitIcons.rotoBrush,
      LumitIcon.refineEdge => LumitIcons.refineEdge,
      LumitIcon.puppetPin => LumitIcons.puppetPin,
      LumitIcon.puppetStarch => LumitIcons.puppetStarch,
      LumitIcon.puppetOverlap => LumitIcons.puppetOverlap,
      LumitIcon.puppetBend => LumitIcons.puppetBend,
      LumitIcon.cameraOrbit => LumitIcons.cameraOrbit,
      LumitIcon.cameraPan => LumitIcons.cameraPan,
      LumitIcon.cameraDolly => LumitIcons.cameraDolly,
      LumitIcon.localAxes => LumitIcons.localAxes,
      LumitIcon.worldAxes => LumitIcons.worldAxes,
      LumitIcon.viewAxes => LumitIcons.viewAxes,
      LumitIcon.collapse => LumitIcons.collapseTransformations,
      LumitIcon.label => LumitIcons.label,
      LumitIcon.magnet => LumitIcons.snap,
      LumitIcon.keyframeFilled => LumitIcons.selectedKey,
      LumitIcon.toneMap => LumitIcons.toneMap,
      LumitIcon.nullLayer => LumitIcons.nullLayer,
      LumitIcon.particles => LumitIcons.particles,
      LumitIcon.smoke => LumitIcons.smoke,
      LumitIcon.cloud => LumitIcons.cloud,
      LumitIcon.roundedRectangle => LumitIcons.roundedRectangle,
      LumitIcon.wireframe => LumitIcons.layerControls,
      LumitIcon.cachedFrames => LumitIcons.still,
      LumitIcon.zoomExtent => null,
    };

/// The one shell behind every painter-drawn mark. Each mark used to be its
/// own [CustomPainter] class repeating the same shell — hold the colour,
/// scale the 24-unit grid onto the canvas, repaint when the colour changes —
/// around a dozen lines of actual drawing. The shell is kept once here; what
/// to draw comes in as a top-level function, and comparing those tear-offs in
/// [shouldRepaint] is also what repaints a swap of one mark for another.
class _GridIconPainter extends CustomPainter {
  final Color color;

  /// What to draw. `s` is the size on this canvas of one unit of the 24-unit
  /// grid every mark's coordinates are given in.
  final void Function(Canvas canvas, Size size, double s, Color color) draw;

  const _GridIconPainter(this.color, this.draw);

  @override
  void paint(Canvas canvas, Size size) =>
      draw(canvas, size, size.shortestSide / _iconGridUnits, color);

  @override
  bool shouldRepaint(_GridIconPainter old) =>
      old.color != color || old.draw != draw;
}

/// The zoom slider's two ends: a landscape — two hills, the taller one behind —
/// on a 24×24 grid, drawn small at the left end and large at the right.
///
/// **Filled, and drawn rather than looked up.** The pair only says "less / more"
/// if the two are plainly different sizes, and the small one has to be well
/// under 16px for that; a stroked glyph there would put its 1.5-unit stroke on
/// a fraction of a pixel and crunch (docs/15 §5). A filled silhouette has
/// no stroke to lose, so it reads at 9px as cleanly as at 14.
void _drawZoomExtent(Canvas canvas, Size size, double s, Color color) {
  Offset at(double x, double y) => Offset(x * s, y * s);
  final paint = Paint()
    ..color = color
    ..style = PaintingStyle.fill;
  // The far hill first, so the near one overlaps it and the two read as
  // depth rather than as one jagged shape.
  canvas.drawPath(
    Path()
      ..moveTo(at(9, 20).dx, at(9, 20).dy)
      ..lineTo(at(15, 6).dx, at(15, 6).dy)
      ..lineTo(at(22, 20).dx, at(22, 20).dy)
      ..close(),
    paint,
  );
  canvas.drawPath(
    Path()
      ..moveTo(at(2, 20).dx, at(2, 20).dy)
      ..lineTo(at(8, 11).dx, at(8, 11).dy)
      ..lineTo(at(14, 20).dx, at(14, 20).dy)
      ..close(),
    paint,
  );
}

class ZoomExtentPainter extends _GridIconPainter {
  const ZoomExtentPainter(Color color) : super(color, _drawZoomExtent);
}
