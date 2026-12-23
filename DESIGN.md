# Design

How Lumit looks, and the parts to build it from. It's dark-first. Paths are under
`flutter_ui/lib/` unless they say otherwise.

## Two styles

**Studio** is the default. Panels sit flush with hairlines between them. **Lantern** lays
them out as cards with a gap and a shadow, with rounder corners, capsule buttons, softer
motion and its own row heights. One widget serves both.

- Get the theme with `final t = ThemeScope.of(context).theme`. Corners and insets are in
  `t.tokens`, surfaces in `t.m`, row heights in `t.density`, and timings in
  `ThemeScope.of(context).motion`. Use them and most widgets need nothing else.
- Where the layout itself has to differ, ask a token such as `t.tokens.roomed`, not which
  style is on. A user's own style can turn that on over Studio.
- Colour scheme, accent, Compact, interface scale, motion level, reduce transparency,
  label case and language are separate settings, and they all combine. Don't assume dark,
  left to right, or that anything moves.
- Look at a change in both styles before calling it done. Style is under Appearance in
  Settings.

## Rules

- Every colour comes from the theme. A colour that comes from the project itself goes
  through `documentColour`.
- The accent has three jobs: the playhead, the one main action, and keyboard focus.
  Selected and on are ink. Keyed is `t.animated`. The one exception is the keyboard on the
  Shortcuts page, where the pressed keys and the keys they lead to take the accent.
- Rings, not borders. A box takes its fill and edge as a pair from `t.m`, such as
  `raisedBox` and `raisedEdge`.
- Corners come from one family that nests. A shadow only where something stands off the
  panel or floats over it.
- Glass only through `t.m.glass`, `GlassChip` or `frosted()`, which all respect reduce
  transparency.
- `t.body` for words, `t.kicker` for container labels, `t.mono` for numbers. Strings stay in
  sentence case, and `t.kickerCase` and `t.paneTitleCase` apply the label case setting.
- Take durations and curves from `motion`. Check `isStill` before animating, and
  `loops(context)` before anything that repeats.
- A control that takes the keyboard holds a `ControlFocusNode`. Escape goes through
  `EscapeLadder`, a drag's through `DragEscape`, a text field's through `onCancelled`.
- Use directional insets and alignment, and `nameDirection()` for names people type.
- No Material widgets. Scroll views already get Lumit's scrollbar.
- Say less on screen. No taglines, helper text or secondary labels. If a screen needs
  them, fix the layout.
- British English, sentence case, calm. No exclamation marks or emoji.

## Components

Look here before making a control. If one is close but can't do something, give it that
option rather than making a new one. Most are exported by `widgets/controls.dart`, the
rest are in `widgets/` and `shell/`.

| For | Use |
|---|---|
| Buttons | `HouseButton` (`primary`, `frameless`, `active`, `small`) |
| Ticks and choices | `HouseCheckbox`, `HouseToggle`, `HouseRadio`, `HouseCard` |
| Text and numbers | `HouseTextField`, `DragValueField`, `HouseSlider` |
| Angles | `TurnsAndDegreesField`, `AngleDial` (`widgets/angle_dial.dart`) |
| Dropdowns | `BareDropdown`, `BareSearchDropdown` for long lists, `BareLazyDropdown` when the options are read from the engine, `dialogDropdown` in windows, `LayerPicker` |
| Menus and popovers | `showLumitPopup` with `FloatSurface`, `MenuRow`, `MenuLabel`, `MenuDivider`, `SubmenuRow` |
| Tooltips | `LumitTooltip` |
| Windows | `showLumitModal`, built with `shell/dialog_frame.dart` (`dialogTitleBar`, `dialogRow`, `dialogFooter`) |
| One question | `askLumitChoice`, `QuestionWindow` |
| Settings | `settingsSection`, `settingsRow` (`shell/settings_rows.dart`) |
| Effect controls | `FxSection` (`panels/fx_section.dart`) |
| Notices | `postNotice` on the app state |
| Progress and marks | `HouseProgressBar`, `DoneMark`, `HintPill`, `HouseBadge`, `GlassChip` |
| Colour and curves | `ColourSwatchButton`, `showColourPicker`, `CurveEditor` |
| Icons | `LumitIcon(LumitIcons.name)` from `icons/lumit_icon.dart`, not the older `lumitIcon()`. Glyphs are drawn in `flutter_ui/tool/icons/glyphs.json` |
| Drag and drop | `LiftDraggable`, `DropZone`, `DropSlot`, `MarqueeSelect` |
| Hover and twirls | `HoverFill` for rows, `HoverMark` for single marks, `TwirlTurn`, `TwirlSweep` so a drag from one twirl sets the rest, `OpenReveal` |
| Narrow toolbars | `FoldingRow` |
| Time, paths, cut edges | `TimeReadout`, `MiddleEllipsis`, `EdgeFade` |

After changing a panel or toolbar, run `flutter test test/frb/panel_width_sweep_test.dart`
from `flutter_ui/`.
