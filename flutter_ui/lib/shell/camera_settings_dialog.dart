// Layer ▸ Camera settings: everything about a camera that is not a keyframed
// row (docs/impl/camera.md §9).
//
// The shape is the Composition settings dialog's, because it is the same kind
// of question: a strip of rows, sections under a rule, Cancel and OK at the
// foot, every change seen at once and written when the button is pressed.
//
// **Four numbers, one lens.** Zoom, angle of view, film size and focal length
// are four readings of the same thing, and editing any one moves the others.
// The arithmetic is the engine's (`cameraLens` and its inverses), so the
// window and the renderer cannot drift apart; the document holds the zoom in
// comp pixels and the film size in millimetres, and the other two are only
// ever shown. The same goes for the aperture and its F-stop.
//
// **An animated channel is read, not written.** A camera whose zoom is keyed
// says so where the well would be: writing a still number over a curve here
// would delete the animation, and this window is not where that decision
// belongs.

import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/src/rust/api/project.dart';

import 'package:lumit_flutter/src/rust/api/lens.dart';

import '../l10n/strings.dart';
import '../panels/lens_window.dart';
import '../state/staged_edit.dart';
import '../theme/theme.dart';
import '../widgets/controls.dart';
import 'dialog_frame.dart';

const double cameraDialogWidth = 460;
const double cameraLabelColumn = 120;
const double cameraRowGap = 12;
const double cameraRowHeight = 30;
const double cameraWell = 90;

/// Which units the window shows its distances in. Display only: the document
/// holds comp pixels and millimetres whichever of these is chosen.
enum CameraUnits { pixels, millimetres, inches }

const double _mmPerInch = 25.4;

Future<bool> showCameraSettingsFrb({
  required BuildContext context,
  required LayerReference layer,
  required BridgeCameraSettings settings,
  required BridgeCameraChannels channels,
  required double compWidth,
}) async {
  final applied = await showLumitModal<bool>(
    context: context,
    id: 'camera-settings',
    builder: (close) => _CameraSettingsBody(
      layer: layer,
      settings: settings,
      channels: channels,
      compWidth: compWidth,
      onDone: close,
    ),
  );
  return applied ?? false;
}

/// The still value of a channel, or null when it is animated - which is what
/// makes the row read rather than edit.
double? staticCameraValue(BridgeScalar scalar) =>
    scalar is BridgeScalar_Static ? scalar.field0 : null;

class _CameraSettingsBody extends StatefulWidget {
  final LayerReference layer;
  final BridgeCameraSettings settings;
  final BridgeCameraChannels channels;
  final double compWidth;
  final void Function(bool?) onDone;

  const _CameraSettingsBody({
    required this.layer,
    required this.settings,
    required this.channels,
    required this.compWidth,
    required this.onDone,
  });

  @override
  State<_CameraSettingsBody> createState() => _CameraSettingsBodyState();
}

class _CameraSettingsBodyState extends State<_CameraSettingsBody> {
  late bool _twoNode;
  late bool _depthOfField;
  late bool _lockToZoom;
  late double _filmMm;
  late double _pxPerMetre;
  late CameraUnits _units;

  double? _zoom;
  double? _focus;
  double? _aperture;
  double? _blur;

  /// What the zoom and the aperture read as in the other units the window
  /// shows. Held rather than computed per build: the maths is the engine's and
  /// a drag would otherwise cross the bridge on every tick.
  late BridgeCameraLens _lens;
  double _fStop = 0;

  /// The presets, read once: the list is the same for the life of the process.
  late final List<double> _presets;
  late final Map<int, String> _builtIn;

  late final Map<int, String> _lensNames;

  BridgeCameraLensChoice? _cameraLens;

  @override
  void initState() {
    super.initState();
    _twoNode = widget.settings.twoNode;
    _depthOfField = widget.settings.depthOfField;
    _lockToZoom = widget.settings.lockToZoom;
    _filmMm = widget.settings.filmSizeMm;
    _pxPerMetre = widget.settings.pxPerMetre;
    _units = CameraUnits.pixels;
    _zoom = staticCameraValue(widget.channels.zoom);
    _focus = staticCameraValue(widget.channels.focusDistance);
    _aperture = staticCameraValue(widget.channels.aperture);
    _blur = staticCameraValue(widget.channels.blurLevel);
    _presets = cameraPresetsMm().toList();
    _builtIn = libraryLensNames().asMap();
    _lensNames = {for (final o in cameraLensOptions()) o.model: o.name};
    _cameraLens = widget.layer.getCameraLens();
    _recompute();
  }

  void _recompute() {
    final zoom = _zoom ?? 0;
    _lens = cameraLens(zoom: zoom, filmMm: _filmMm, compW: widget.compWidth);
    _fStop = cameraFStop(zoom: zoom, aperture: _aperture ?? 0);
  }

  void _setZoom(double zoom) => setState(() {
        _zoom = zoom;
        if (_lockToZoom && _focus != null) _focus = zoom;
        _recompute();
      });

  void _setAperture(double aperture) => setState(() {
        _aperture = aperture;
        _recompute();
      });

  /// How many of the chosen units one comp pixel is. Pixels are the document's
  /// own, and the other two go through the film size the way a focal length
  /// does.
  double get _unitScale => switch (_units) {
        CameraUnits.pixels => 1,
        CameraUnits.millimetres => _filmMm / widget.compWidth,
        CameraUnits.inches => _filmMm / widget.compWidth / _mmPerInch,
      };

  int get _unitDecimals => _units == CameraUnits.pixels ? 0 : 2;

  String get _unitLabel => switch (_units) {
        CameraUnits.pixels => l10n.unitSymbolPx,
        CameraUnits.millimetres => l10n.unitSymbolMm,
        CameraUnits.inches => l10n.unitSymbolInches,
      };

  double? get _preset {
    for (final mm in _presets) {
      if ((mm - _lens.focalMm).abs() < 0.05) return mm;
    }
    return null;
  }

  final StagedEdit _staged = StagedEdit();

  @override
  void setState(VoidCallback fn) {
    super.setState(fn);
    _staged.tick(
        ProjectReference(internalid: widget.layer.internalprojectId), _write);
  }

  @override
  void dispose() {
    _staged.cancel();
    super.dispose();
  }

  void _confirm() {
    _staged.commit();
    widget.onDone(true);
  }

  /// Write what changed. One settings op, and one transform batch carrying
  /// only the still channels that actually moved - an animated one is never
  /// among them.
  void _write() {
    widget.layer.setCameraSettingsAndLens(
      settings: BridgeCameraSettings(
        twoNode: _twoNode,
        depthOfField: _depthOfField,
        lockToZoom: _lockToZoom,
        filmSizeMm: _filmMm,
        pxPerMetre: _pxPerMetre,
      ),
      lens: _cameraLens,
    );
    final props = <BridgeTransformProp>[];
    final values = <BridgeScalar>[];
    void put(BridgeTransformProp prop, double? now, BridgeScalar was) {
      if (now == null) return;
      if (was is BridgeScalar_Static && was.field0 == now) return;
      props.add(prop);
      values.add(BridgeScalar.static_(now));
    }

    put(BridgeTransformProp.zoom, _zoom, widget.channels.zoom);
    put(BridgeTransformProp.focusDistance, _focus,
        widget.channels.focusDistance);
    put(BridgeTransformProp.aperture, _aperture, widget.channels.aperture);
    put(BridgeTransformProp.blurLevel, _blur, widget.channels.blurLevel);
    if (props.isNotEmpty) {
      widget.layer.setTransforms(props: props, values: values);
    }
  }

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    return DialogFrame(
      width: cameraDialogWidth,
      children: [
        dialogTitleBar(
          t,
          title: l10n.cameraSettings,
          onClose: () => widget.onDone(false),
          keyPrefix: 'camera',
        ),
        Flexible(
          child: SingleChildScrollView(
            child: Column(
              mainAxisSize: MainAxisSize.min,
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                Padding(
                  padding: const EdgeInsets.fromLTRB(
                      dialogPadding, dialogPadding, dialogPadding, 10),
                  child: Column(
                    mainAxisSize: MainAxisSize.min,
                    crossAxisAlignment: CrossAxisAlignment.stretch,
                    children: [
                      _row(t, l10n.cameraType, _typeRow(t)),
                      _row(t, l10n.exportPreset, _presetRow(t)),
                      _row(t, l10n.cameraUnits, _unitsRow(t)),
                    ],
                  ),
                ),
                dialogSection(t, l10n.cameraOptions, [
                  _row(t, l10n.sourceZoom,
                      _distanceRow(t, 'zoom', _zoom, _setZoom)),
                  _row(t, l10n.cameraAngleOfView, _angleRow(t)),
                  _row(t, l10n.cameraFilmSize, _filmRow(t)),
                  _row(t, l10n.cameraFocalLength, _focalRow(t)),
                  _row(t, l10n.cameraPixelsPerMetre, _metreRow(t)),
                ]),
                dialogSection(t, l10n.cameraDepthOfField, [
                  _row(t, l10n.cameraDepthOfField, _depthRow(t)),
                  _row(
                      t,
                      l10n.cameraFocusDistance,
                      _distanceRow(t, 'focus', _focus,
                          (v) => setState(() => _focus = v))),
                  _row(t, l10n.cameraLockToZoom, _lockRow(t)),
                  // A finer drag than the two distances above it: an aperture is a
                  // fraction of their size, and the F-stop beside it swings on it.
                  _row(
                      t,
                      l10n.cameraAperture,
                      _distanceRow(t, 'aperture', _aperture, _setAperture,
                          min: 0, speed: 0.5)),
                  _row(t, l10n.cameraFStop, _fStopRow(t)),
                  _row(t, l10n.cameraBlurLevel, _blurRow(t)),
                ]),
                dialogSection(t, l10n.cameraLens, [
                  _row(t, l10n.cameraLens, _lensRow(t)),
                  dialogRow(t, l10n.cameraLensDrives, _drivesRow(t),
                      labelColumn: cameraLabelColumn,
                      gap: cameraRowGap,
                      minHeight: cameraRowHeight,
                      dimmed: _cameraLens == null),
                  dialogRow(t, l10n.cameraLensCharacter, _characterRow(t),
                      labelColumn: cameraLabelColumn,
                      gap: cameraRowGap,
                      minHeight: cameraRowHeight,
                      dimmed: _cameraLens == null),
                ]),
              ],
            ),
          ),
        ),
        dialogFooter(
          t,
          keyPrefix: 'camera',
          actions: [
            HouseButton(
              key: const ValueKey('camera-cancel'),
              padding: const EdgeInsets.symmetric(horizontal: 12),
              onPressed: () => widget.onDone(false),
              child: Text(l10n.cancel),
            ),
            HouseButton(
              key: const ValueKey('camera-apply'),
              primary: true,
              autofocus: true,
              padding: const EdgeInsets.symmetric(horizontal: 16),
              onPressed: _confirm,
              child: Text(l10n.apply),
            ),
          ],
        ),
      ],
    );
  }

  Widget _typeRow(LumitTheme t) => dialogDropdown<bool>(
        t,
        id: 'camera-type',
        value: _twoNode,
        options: const [false, true],
        label: (two) => two ? l10n.cameraTwoNode : l10n.cameraOneNode,
        onChanged: (two) => setState(() => _twoNode = two),
        width: cameraWell + 60,
      );

  Widget _presetRow(LumitTheme t) => _zoom == null
      ? _animated(t, 'preset')
      : dialogDropdown<double?>(
        t,
        id: 'camera-preset',
        value: _preset,
        options: [null, ..._presets],
        label: (mm) => mm == null
            ? l10n.custom
            : l10n.cameraPresetMm(mm.toStringAsFixed(0)),
        // A preset is a focal length, so picking one is the focal-length well
        // being typed into - the zoom follows, and the angle of view with it.
        onChanged: (mm) {
          if (mm != null) _setFocal(mm);
        },
        width: cameraWell + 60,
      );

  Widget _unitsRow(LumitTheme t) => dialogDropdown<CameraUnits>(
        t,
        id: 'camera-units',
        value: _units,
        options: CameraUnits.values,
        label: (u) => switch (u) {
          CameraUnits.pixels => l10n.unitPixels,
          CameraUnits.millimetres => l10n.unitMillimetres,
          CameraUnits.inches => l10n.unitInches,
        },
        onChanged: (u) => setState(() => _units = u),
        width: cameraWell + 60,
      );

  /// One of the three distances the units apply to. [value] is null on an
  /// animated channel, and the row then says so instead of offering a well.
  Widget _distanceRow(
          LumitTheme t, String id, double? value, ValueChanged<double> set,
          {double min = 1, double speed = 4}) =>
      value == null
          ? _animated(t, id)
          : Row(
              children: [
                SizedBox(
                  width: cameraWell,
                  height: dialogControlHeight,
                  child: DragValueField(
                    key: ValueKey<String>('camera-$id'),
                    stageLive: false,
                    value: value * _unitScale,
                    min: min * _unitScale,
                    max: 1000000,
                    speed: speed,
                    decimals: _unitDecimals,
                    fill: t.surface0,
                    onChanged: (v) => set(v.toDouble() / _unitScale),
                    onChangeLive: (v) => set(v.toDouble() / _unitScale),
                  ),
                ),
                const SizedBox(width: 6),
                Text(_unitLabel, style: dialogMono(t)),
              ],
            );

  Widget _angleRow(LumitTheme t) => _zoom == null
      ? _animated(t, 'angle')
      : Row(
          children: [
            SizedBox(
              width: cameraWell,
              height: dialogControlHeight,
              child: DragValueField(
                key: const ValueKey('camera-angle'),
                stageLive: false,
                value: _lens.angleDeg,
                min: 0.1,
                max: 179.9,
                decimals: 1,
                speed: 0.5,
                fill: t.surface0,
                onChanged: (v) => _setZoom(cameraZoomForAngle(
                    angleDeg: v.toDouble(), compW: widget.compWidth)),
                onChangeLive: (v) => _setZoom(cameraZoomForAngle(
                    angleDeg: v.toDouble(), compW: widget.compWidth)),
              ),
            ),
            const SizedBox(width: 6),
            Text(l10n.unitSymbolDegrees, style: dialogMono(t)),
          ],
        );

  Widget _metreRow(LumitTheme t) => Row(
        children: [
          SizedBox(
            width: cameraWell,
            height: dialogControlHeight,
            child: DragValueField(
              key: const ValueKey('camera-px-per-metre'),
              stageLive: false,
              value: _pxPerMetre,
              min: 1,
              max: 100000,
              decimals: 0,
              fill: t.surface0,
              onChanged: (v) => setState(() => _pxPerMetre = v.toDouble()),
              onChangeLive: (v) => setState(() => _pxPerMetre = v.toDouble()),
            ),
          ),
          const SizedBox(width: 6),
          Text(l10n.unitSymbolPx, style: dialogMono(t)),
        ],
      );

  Widget _filmRow(LumitTheme t) => Row(
        children: [
          SizedBox(
            width: cameraWell,
            height: dialogControlHeight,
            child: DragValueField(
              key: const ValueKey('camera-film'),
              stageLive: false,
              value: _filmMm,
              min: 1,
              max: 1000,
              decimals: 2,
              fill: t.surface0,
              // The zoom is left where it is, so the picture does not move:
              // a wider sensor is a longer lens taking in the same view.
              onChanged: (v) => setState(() {
                _filmMm = v.toDouble();
                _recompute();
              }),
              onChangeLive: (v) => setState(() {
                _filmMm = v.toDouble();
                _recompute();
              }),
            ),
          ),
          const SizedBox(width: 6),
          Text(l10n.unitSymbolMm, style: dialogMono(t)),
        ],
      );

  Widget _focalRow(LumitTheme t) => _zoom == null
      ? _animated(t, 'focal')
      : Row(
          children: [
            SizedBox(
              width: cameraWell,
              height: dialogControlHeight,
              child: DragValueField(
                key: const ValueKey('camera-focal'),
                stageLive: false,
                value: _lens.focalMm,
                min: 1,
                max: 10000,
                decimals: 2,
                fill: t.surface0,
                onChanged: (v) => _setFocal(v.toDouble()),
                onChangeLive: (v) => _setFocal(v.toDouble()),
              ),
            ),
            const SizedBox(width: 6),
            Text(l10n.unitSymbolMm, style: dialogMono(t)),
          ],
        );

  Widget _depthRow(LumitTheme t) => Align(
        alignment: AlignmentDirectional.centerStart,
        child: HouseCheckbox(
          key: const ValueKey('camera-dof'),
          value: _depthOfField,
          onChanged: (on) => setState(() => _depthOfField = on),
        ),
      );

  Widget _lockRow(LumitTheme t) => Align(
        alignment: AlignmentDirectional.centerStart,
        child: HouseCheckbox(
          key: const ValueKey('camera-lock'),
          value: _lockToZoom,
          // Ticking it is what makes the two agree; from then on the zoom
          // carries the focus distance with it.
          onChanged: (on) => setState(() {
            _lockToZoom = on;
            if (on && _zoom != null && _focus != null) _focus = _zoom;
          }),
        ),
      );

  Widget _fStopRow(LumitTheme t) => _aperture == null || _zoom == null
      ? _animated(t, 'fstop')
      : Align(
          alignment: AlignmentDirectional.centerStart,
          child: SizedBox(
          width: cameraWell,
          height: dialogControlHeight,
          child: DragValueField(
            key: const ValueKey('camera-fstop'),
            stageLive: false,
            value: _fStop,
            min: 0.1,
            max: 1000,
            decimals: 1,
            speed: 0.1,
            fill: t.surface0,
            onChanged: (v) => _setAperture(
                cameraApertureForFStop(fStop: v.toDouble(), zoom: _zoom ?? 0)),
            onChangeLive: (v) => _setAperture(
                cameraApertureForFStop(fStop: v.toDouble(), zoom: _zoom ?? 0)),
          ),
          ),
        );

  Widget _blurRow(LumitTheme t) => _blur == null
      ? _animated(t, 'blur')
      : Row(
          children: [
            SizedBox(
              width: cameraWell,
              height: dialogControlHeight,
              child: DragValueField(
                key: const ValueKey('camera-blur'),
                stageLive: false,
                value: _blur!,
                min: 0,
                max: 100,
                decimals: 0,
                speed: 0.5,
                fill: t.surface0,
                onChanged: (v) => setState(() => _blur = v.toDouble()),
              ),
            ),
            const SizedBox(width: 6),
            Text(l10n.unitSymbolPercent, style: dialogMono(t)),
          ],
        );

  void _pickLens(int? index) => setState(() {
        if (index == null) {
          _cameraLens = null;
        } else if (index >= 0) {
          _cameraLens = BridgeCameraLensChoice(
              drives: _cameraLens?.drives ?? true,
              lensModel: index,
              character: _cameraLens?.character ?? 1);
        }
      });

  Future<void> _editLens() async {
    final was = _cameraLens;
    final chosen = await pickLens(
      context: context,
      kept: was?.kept,
      model: was?.lensModel ?? 0,
      fstop: _aperture == null || _zoom == null ? null : _fStop,
      keptLabel: l10n.lensKeptCamera,
    );
    if (chosen == null || !mounted) return;
    setState(() => _cameraLens = BridgeCameraLensChoice(
          drives: was?.drives ?? true,
          lensModel: chosen.library ?? was?.lensModel ?? 0,
          kept: chosen.lens,
          character: was?.character ?? 1,
        ));
    if (chosen.fstop case final f?) {
      _setAperture(cameraApertureForFStop(fStop: f, zoom: _zoom ?? 0));
    }
  }

  Widget _lensRow(LumitTheme t) {
    final lens = _cameraLens;
    final kept = lens?.kept;
    final models = <int?>[null, if (kept != null) -1, ..._lensNames.keys];
    final selected = kept != null ? -1 : lens?.lensModel;
    return Row(
      children: [
        Expanded(
          child: SizedBox(
            height: dialogControlHeight,
            child: BareSearchDropdown(
              key: const ValueKey('camera-lens'),
              value: models.indexOf(selected),
              options: [
                l10n.none,
                if (kept != null) kept.name,
                ..._lensNames.values
              ],
              group: (name) {
                if (name == l10n.none) return null;
                if (name == kept?.name) return l10n.lensKeptCamera;
                return _builtIn.containsValue(name)
                    ? l10n.lensBuiltIn
                    : l10n.effectPresets;
              },
              onChanged: (i) => _pickLens(models[i]),
            ),
          ),
        ),
        const SizedBox(width: 6),
        SizedBox(
          height: dialogControlHeight,
          child: HouseButton(
            key: const ValueKey('camera-edit-lens'),
            padding: const EdgeInsets.symmetric(horizontal: 10),
            onPressed: kept == null &&
                    lens != null &&
                    !_builtIn.containsKey(lens.lensModel)
                ? null
                : _editLens,
            child: Text(l10n.fxEditLens),
          ),
        ),
      ],
    );
  }

  Widget _drivesRow(LumitTheme t) => Align(
        alignment: AlignmentDirectional.centerStart,
        child: HouseCheckbox(
          key: const ValueKey('camera-lens-drives'),
          value: _cameraLens?.drives ?? false,
          onChanged: _cameraLens == null
              ? null
              : (on) => setState(() => _cameraLens = BridgeCameraLensChoice(
                  drives: on,
                  lensModel: _cameraLens!.lensModel,
                  kept: _cameraLens!.kept,
                  character: _cameraLens!.character)),
        ),
      );

  Widget _characterRow(LumitTheme t) => Row(
        children: [
          SizedBox(
            width: cameraWell,
            height: dialogControlHeight,
            child: DragValueField(
              key: const ValueKey('camera-lens-character'),
              value: (_cameraLens?.character ?? 1) * 100,
              min: 0,
              max: 200,
              decimals: 0,
              speed: 0.5,
              fill: t.surface0,
              onChanged: (v) {
                final lens = _cameraLens;
                if (lens == null) return;
                setState(() => _cameraLens = BridgeCameraLensChoice(
                    drives: lens.drives,
                    lensModel: lens.lensModel,
                    kept: lens.kept,
                    character: v.toDouble() / 100));
              },
            ),
          ),
          const SizedBox(width: 6),
          Text(l10n.unitSymbolPercent, style: dialogMono(t)),
        ],
      );

  void _setFocal(double mm) => _setZoom(cameraZoomForFocal(
      focalMm: mm, filmMm: _filmMm, compW: widget.compWidth));

  Widget _animated(LumitTheme t, String id) => Align(
        alignment: AlignmentDirectional.centerStart,
        child: Text(
          l10n.animated,
          key: ValueKey<String>('camera-$id-animated'),
          style: t.small.copyWith(color: t.textMuted),
        ),
      );

  Widget _row(LumitTheme t, String label, Widget control) => dialogRow(
        t,
        label,
        control,
        labelColumn: cameraLabelColumn,
        gap: cameraRowGap,
        minHeight: cameraRowHeight,
      );
}
