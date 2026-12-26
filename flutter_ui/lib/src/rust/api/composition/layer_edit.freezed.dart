// GENERATED CODE - DO NOT MODIFY BY HAND
// coverage:ignore-file
// ignore_for_file: type=lint
// ignore_for_file: unused_element, deprecated_member_use, deprecated_member_use_from_same_package, use_function_type_syntax_for_parameters, unnecessary_const, avoid_init_to_null, invalid_override_different_default_values_named, prefer_expression_function_bodies, annotate_overrides, invalid_annotation_target, unnecessary_question_mark

part of 'layer_edit.dart';

// **************************************************************************
// FreezedGenerator
// **************************************************************************

// dart format off
T _$identity<T>(T value) => value;

/// @nodoc
mixin _$BridgeLayerEdit {
  @override
  bool operator ==(Object other) {
    return identical(this, other) ||
        (other.runtimeType == runtimeType && other is BridgeLayerEdit);
  }

  @override
  int get hashCode => runtimeType.hashCode;

  @override
  String toString() {
    return 'BridgeLayerEdit()';
  }
}

/// @nodoc
class $BridgeLayerEditCopyWith<$Res> {
  $BridgeLayerEditCopyWith(
      BridgeLayerEdit _, $Res Function(BridgeLayerEdit) __);
}

/// Adds pattern-matching-related methods to [BridgeLayerEdit].
extension BridgeLayerEditPatterns on BridgeLayerEdit {
  /// A variant of `map` that fallback to returning `orElse`.
  ///
  /// It is equivalent to doing:
  /// ```dart
  /// switch (sealedClass) {
  ///   case final Subclass value:
  ///     return ...;
  ///   case _:
  ///     return orElse();
  /// }
  /// ```

  @optionalTypeArgs
  TResult maybeMap<TResult extends Object?>({
    TResult Function(BridgeLayerEdit_Duplicate value)? duplicate,
    TResult Function(BridgeLayerEdit_ReplaceSource value)? replaceSource,
    TResult Function(BridgeLayerEdit_Remove value)? remove,
    TResult Function(BridgeLayerEdit_Paste value)? paste,
    TResult Function(BridgeLayerEdit_NewBus value)? newBus,
    TResult Function(BridgeLayerEdit_Effect value)? effect,
    TResult Function(BridgeLayerEdit_Label value)? label,
    TResult Function(BridgeLayerEdit_Switch value)? switch_,
    TResult Function(BridgeLayerEdit_Channels value)? channels,
    TResult Function(BridgeLayerEdit_Automation value)? automation,
    TResult Function(BridgeLayerEdit_SoloSafe value)? soloSafe,
    TResult Function(BridgeLayerEdit_Gain value)? gain,
    TResult Function(BridgeLayerEdit_ResetLevel value)? resetLevel,
    TResult Function(BridgeLayerEdit_Duck value)? duck,
    TResult Function(BridgeLayerEdit_Output value)? output,
    TResult Function(BridgeLayerEdit_Send value)? send,
    TResult Function(BridgeLayerEdit_MuteSend value)? muteSend,
    TResult Function(BridgeLayerEdit_Retime value)? retime,
    TResult Function(BridgeLayerEdit_RetimeMaps value)? retimeMaps,
    TResult Function(BridgeLayerEdit_Stretch value)? stretch,
    TResult Function(BridgeLayerEdit_Freeze value)? freeze,
    TResult Function(BridgeLayerEdit_Interpolation value)? interpolation,
    required TResult orElse(),
  }) {
    final _that = this;
    switch (_that) {
      case BridgeLayerEdit_Duplicate() when duplicate != null:
        return duplicate(_that);
      case BridgeLayerEdit_ReplaceSource() when replaceSource != null:
        return replaceSource(_that);
      case BridgeLayerEdit_Remove() when remove != null:
        return remove(_that);
      case BridgeLayerEdit_Paste() when paste != null:
        return paste(_that);
      case BridgeLayerEdit_NewBus() when newBus != null:
        return newBus(_that);
      case BridgeLayerEdit_Effect() when effect != null:
        return effect(_that);
      case BridgeLayerEdit_Label() when label != null:
        return label(_that);
      case BridgeLayerEdit_Switch() when switch_ != null:
        return switch_(_that);
      case BridgeLayerEdit_Channels() when channels != null:
        return channels(_that);
      case BridgeLayerEdit_Automation() when automation != null:
        return automation(_that);
      case BridgeLayerEdit_SoloSafe() when soloSafe != null:
        return soloSafe(_that);
      case BridgeLayerEdit_Gain() when gain != null:
        return gain(_that);
      case BridgeLayerEdit_ResetLevel() when resetLevel != null:
        return resetLevel(_that);
      case BridgeLayerEdit_Duck() when duck != null:
        return duck(_that);
      case BridgeLayerEdit_Output() when output != null:
        return output(_that);
      case BridgeLayerEdit_Send() when send != null:
        return send(_that);
      case BridgeLayerEdit_MuteSend() when muteSend != null:
        return muteSend(_that);
      case BridgeLayerEdit_Retime() when retime != null:
        return retime(_that);
      case BridgeLayerEdit_RetimeMaps() when retimeMaps != null:
        return retimeMaps(_that);
      case BridgeLayerEdit_Stretch() when stretch != null:
        return stretch(_that);
      case BridgeLayerEdit_Freeze() when freeze != null:
        return freeze(_that);
      case BridgeLayerEdit_Interpolation() when interpolation != null:
        return interpolation(_that);
      case _:
        return orElse();
    }
  }

  /// A `switch`-like method, using callbacks.
  ///
  /// Callbacks receives the raw object, upcasted.
  /// It is equivalent to doing:
  /// ```dart
  /// switch (sealedClass) {
  ///   case final Subclass value:
  ///     return ...;
  ///   case final Subclass2 value:
  ///     return ...;
  /// }
  /// ```

  @optionalTypeArgs
  TResult map<TResult extends Object?>({
    required TResult Function(BridgeLayerEdit_Duplicate value) duplicate,
    required TResult Function(BridgeLayerEdit_ReplaceSource value)
        replaceSource,
    required TResult Function(BridgeLayerEdit_Remove value) remove,
    required TResult Function(BridgeLayerEdit_Paste value) paste,
    required TResult Function(BridgeLayerEdit_NewBus value) newBus,
    required TResult Function(BridgeLayerEdit_Effect value) effect,
    required TResult Function(BridgeLayerEdit_Label value) label,
    required TResult Function(BridgeLayerEdit_Switch value) switch_,
    required TResult Function(BridgeLayerEdit_Channels value) channels,
    required TResult Function(BridgeLayerEdit_Automation value) automation,
    required TResult Function(BridgeLayerEdit_SoloSafe value) soloSafe,
    required TResult Function(BridgeLayerEdit_Gain value) gain,
    required TResult Function(BridgeLayerEdit_ResetLevel value) resetLevel,
    required TResult Function(BridgeLayerEdit_Duck value) duck,
    required TResult Function(BridgeLayerEdit_Output value) output,
    required TResult Function(BridgeLayerEdit_Send value) send,
    required TResult Function(BridgeLayerEdit_MuteSend value) muteSend,
    required TResult Function(BridgeLayerEdit_Retime value) retime,
    required TResult Function(BridgeLayerEdit_RetimeMaps value) retimeMaps,
    required TResult Function(BridgeLayerEdit_Stretch value) stretch,
    required TResult Function(BridgeLayerEdit_Freeze value) freeze,
    required TResult Function(BridgeLayerEdit_Interpolation value)
        interpolation,
  }) {
    final _that = this;
    switch (_that) {
      case BridgeLayerEdit_Duplicate():
        return duplicate(_that);
      case BridgeLayerEdit_ReplaceSource():
        return replaceSource(_that);
      case BridgeLayerEdit_Remove():
        return remove(_that);
      case BridgeLayerEdit_Paste():
        return paste(_that);
      case BridgeLayerEdit_NewBus():
        return newBus(_that);
      case BridgeLayerEdit_Effect():
        return effect(_that);
      case BridgeLayerEdit_Label():
        return label(_that);
      case BridgeLayerEdit_Switch():
        return switch_(_that);
      case BridgeLayerEdit_Channels():
        return channels(_that);
      case BridgeLayerEdit_Automation():
        return automation(_that);
      case BridgeLayerEdit_SoloSafe():
        return soloSafe(_that);
      case BridgeLayerEdit_Gain():
        return gain(_that);
      case BridgeLayerEdit_ResetLevel():
        return resetLevel(_that);
      case BridgeLayerEdit_Duck():
        return duck(_that);
      case BridgeLayerEdit_Output():
        return output(_that);
      case BridgeLayerEdit_Send():
        return send(_that);
      case BridgeLayerEdit_MuteSend():
        return muteSend(_that);
      case BridgeLayerEdit_Retime():
        return retime(_that);
      case BridgeLayerEdit_RetimeMaps():
        return retimeMaps(_that);
      case BridgeLayerEdit_Stretch():
        return stretch(_that);
      case BridgeLayerEdit_Freeze():
        return freeze(_that);
      case BridgeLayerEdit_Interpolation():
        return interpolation(_that);
    }
  }

  /// A variant of `map` that fallback to returning `null`.
  ///
  /// It is equivalent to doing:
  /// ```dart
  /// switch (sealedClass) {
  ///   case final Subclass value:
  ///     return ...;
  ///   case _:
  ///     return null;
  /// }
  /// ```

  @optionalTypeArgs
  TResult? mapOrNull<TResult extends Object?>({
    TResult? Function(BridgeLayerEdit_Duplicate value)? duplicate,
    TResult? Function(BridgeLayerEdit_ReplaceSource value)? replaceSource,
    TResult? Function(BridgeLayerEdit_Remove value)? remove,
    TResult? Function(BridgeLayerEdit_Paste value)? paste,
    TResult? Function(BridgeLayerEdit_NewBus value)? newBus,
    TResult? Function(BridgeLayerEdit_Effect value)? effect,
    TResult? Function(BridgeLayerEdit_Label value)? label,
    TResult? Function(BridgeLayerEdit_Switch value)? switch_,
    TResult? Function(BridgeLayerEdit_Channels value)? channels,
    TResult? Function(BridgeLayerEdit_Automation value)? automation,
    TResult? Function(BridgeLayerEdit_SoloSafe value)? soloSafe,
    TResult? Function(BridgeLayerEdit_Gain value)? gain,
    TResult? Function(BridgeLayerEdit_ResetLevel value)? resetLevel,
    TResult? Function(BridgeLayerEdit_Duck value)? duck,
    TResult? Function(BridgeLayerEdit_Output value)? output,
    TResult? Function(BridgeLayerEdit_Send value)? send,
    TResult? Function(BridgeLayerEdit_MuteSend value)? muteSend,
    TResult? Function(BridgeLayerEdit_Retime value)? retime,
    TResult? Function(BridgeLayerEdit_RetimeMaps value)? retimeMaps,
    TResult? Function(BridgeLayerEdit_Stretch value)? stretch,
    TResult? Function(BridgeLayerEdit_Freeze value)? freeze,
    TResult? Function(BridgeLayerEdit_Interpolation value)? interpolation,
  }) {
    final _that = this;
    switch (_that) {
      case BridgeLayerEdit_Duplicate() when duplicate != null:
        return duplicate(_that);
      case BridgeLayerEdit_ReplaceSource() when replaceSource != null:
        return replaceSource(_that);
      case BridgeLayerEdit_Remove() when remove != null:
        return remove(_that);
      case BridgeLayerEdit_Paste() when paste != null:
        return paste(_that);
      case BridgeLayerEdit_NewBus() when newBus != null:
        return newBus(_that);
      case BridgeLayerEdit_Effect() when effect != null:
        return effect(_that);
      case BridgeLayerEdit_Label() when label != null:
        return label(_that);
      case BridgeLayerEdit_Switch() when switch_ != null:
        return switch_(_that);
      case BridgeLayerEdit_Channels() when channels != null:
        return channels(_that);
      case BridgeLayerEdit_Automation() when automation != null:
        return automation(_that);
      case BridgeLayerEdit_SoloSafe() when soloSafe != null:
        return soloSafe(_that);
      case BridgeLayerEdit_Gain() when gain != null:
        return gain(_that);
      case BridgeLayerEdit_ResetLevel() when resetLevel != null:
        return resetLevel(_that);
      case BridgeLayerEdit_Duck() when duck != null:
        return duck(_that);
      case BridgeLayerEdit_Output() when output != null:
        return output(_that);
      case BridgeLayerEdit_Send() when send != null:
        return send(_that);
      case BridgeLayerEdit_MuteSend() when muteSend != null:
        return muteSend(_that);
      case BridgeLayerEdit_Retime() when retime != null:
        return retime(_that);
      case BridgeLayerEdit_RetimeMaps() when retimeMaps != null:
        return retimeMaps(_that);
      case BridgeLayerEdit_Stretch() when stretch != null:
        return stretch(_that);
      case BridgeLayerEdit_Freeze() when freeze != null:
        return freeze(_that);
      case BridgeLayerEdit_Interpolation() when interpolation != null:
        return interpolation(_that);
      case _:
        return null;
    }
  }

  /// A variant of `when` that fallback to an `orElse` callback.
  ///
  /// It is equivalent to doing:
  /// ```dart
  /// switch (sealedClass) {
  ///   case Subclass(:final field):
  ///     return ...;
  ///   case _:
  ///     return orElse();
  /// }
  /// ```

  @optionalTypeArgs
  TResult maybeWhen<TResult extends Object?>({
    TResult Function()? duplicate,
    TResult Function(ItemReference item)? replaceSource,
    TResult Function()? remove,
    TResult Function(List<String> documents, int? atFrame)? paste,
    TResult Function(int? row)? newBus,
    TResult Function(String name)? effect,
    TResult Function(int value)? label,
    TResult Function(BridgeLayerSwitch which, bool enabled)? switch_,
    TResult Function(BridgeAudioChannelLayout layout)? channels,
    TResult Function(BridgeAutomationMode mode)? automation,
    TResult Function(bool enabled)? soloSafe,
    TResult Function(double db)? gain,
    TResult Function(bool pan, int frame)? resetLevel,
    TResult Function(BridgeDuck? value)? duck,
    TResult Function(UuidValue? bus)? output,
    TResult Function(UuidValue bus, bool enabled)? send,
    TResult Function(UuidValue bus, bool muted)? muteSend,
    TResult Function(bool enabled)? retime,
    TResult Function(List<(UuidValue, BridgeScalar)> maps)? retimeMaps,
    TResult Function(double speedPercent)? stretch,
    TResult Function(int frame, int holdFrames)? freeze,
    TResult Function(BridgeRetimeInterp value)? interpolation,
    required TResult orElse(),
  }) {
    final _that = this;
    switch (_that) {
      case BridgeLayerEdit_Duplicate() when duplicate != null:
        return duplicate();
      case BridgeLayerEdit_ReplaceSource() when replaceSource != null:
        return replaceSource(_that.item);
      case BridgeLayerEdit_Remove() when remove != null:
        return remove();
      case BridgeLayerEdit_Paste() when paste != null:
        return paste(_that.documents, _that.atFrame);
      case BridgeLayerEdit_NewBus() when newBus != null:
        return newBus(_that.row);
      case BridgeLayerEdit_Effect() when effect != null:
        return effect(_that.name);
      case BridgeLayerEdit_Label() when label != null:
        return label(_that.value);
      case BridgeLayerEdit_Switch() when switch_ != null:
        return switch_(_that.which, _that.enabled);
      case BridgeLayerEdit_Channels() when channels != null:
        return channels(_that.layout);
      case BridgeLayerEdit_Automation() when automation != null:
        return automation(_that.mode);
      case BridgeLayerEdit_SoloSafe() when soloSafe != null:
        return soloSafe(_that.enabled);
      case BridgeLayerEdit_Gain() when gain != null:
        return gain(_that.db);
      case BridgeLayerEdit_ResetLevel() when resetLevel != null:
        return resetLevel(_that.pan, _that.frame);
      case BridgeLayerEdit_Duck() when duck != null:
        return duck(_that.value);
      case BridgeLayerEdit_Output() when output != null:
        return output(_that.bus);
      case BridgeLayerEdit_Send() when send != null:
        return send(_that.bus, _that.enabled);
      case BridgeLayerEdit_MuteSend() when muteSend != null:
        return muteSend(_that.bus, _that.muted);
      case BridgeLayerEdit_Retime() when retime != null:
        return retime(_that.enabled);
      case BridgeLayerEdit_RetimeMaps() when retimeMaps != null:
        return retimeMaps(_that.maps);
      case BridgeLayerEdit_Stretch() when stretch != null:
        return stretch(_that.speedPercent);
      case BridgeLayerEdit_Freeze() when freeze != null:
        return freeze(_that.frame, _that.holdFrames);
      case BridgeLayerEdit_Interpolation() when interpolation != null:
        return interpolation(_that.value);
      case _:
        return orElse();
    }
  }

  /// A `switch`-like method, using callbacks.
  ///
  /// As opposed to `map`, this offers destructuring.
  /// It is equivalent to doing:
  /// ```dart
  /// switch (sealedClass) {
  ///   case Subclass(:final field):
  ///     return ...;
  ///   case Subclass2(:final field2):
  ///     return ...;
  /// }
  /// ```

  @optionalTypeArgs
  TResult when<TResult extends Object?>({
    required TResult Function() duplicate,
    required TResult Function(ItemReference item) replaceSource,
    required TResult Function() remove,
    required TResult Function(List<String> documents, int? atFrame) paste,
    required TResult Function(int? row) newBus,
    required TResult Function(String name) effect,
    required TResult Function(int value) label,
    required TResult Function(BridgeLayerSwitch which, bool enabled) switch_,
    required TResult Function(BridgeAudioChannelLayout layout) channels,
    required TResult Function(BridgeAutomationMode mode) automation,
    required TResult Function(bool enabled) soloSafe,
    required TResult Function(double db) gain,
    required TResult Function(bool pan, int frame) resetLevel,
    required TResult Function(BridgeDuck? value) duck,
    required TResult Function(UuidValue? bus) output,
    required TResult Function(UuidValue bus, bool enabled) send,
    required TResult Function(UuidValue bus, bool muted) muteSend,
    required TResult Function(bool enabled) retime,
    required TResult Function(List<(UuidValue, BridgeScalar)> maps) retimeMaps,
    required TResult Function(double speedPercent) stretch,
    required TResult Function(int frame, int holdFrames) freeze,
    required TResult Function(BridgeRetimeInterp value) interpolation,
  }) {
    final _that = this;
    switch (_that) {
      case BridgeLayerEdit_Duplicate():
        return duplicate();
      case BridgeLayerEdit_ReplaceSource():
        return replaceSource(_that.item);
      case BridgeLayerEdit_Remove():
        return remove();
      case BridgeLayerEdit_Paste():
        return paste(_that.documents, _that.atFrame);
      case BridgeLayerEdit_NewBus():
        return newBus(_that.row);
      case BridgeLayerEdit_Effect():
        return effect(_that.name);
      case BridgeLayerEdit_Label():
        return label(_that.value);
      case BridgeLayerEdit_Switch():
        return switch_(_that.which, _that.enabled);
      case BridgeLayerEdit_Channels():
        return channels(_that.layout);
      case BridgeLayerEdit_Automation():
        return automation(_that.mode);
      case BridgeLayerEdit_SoloSafe():
        return soloSafe(_that.enabled);
      case BridgeLayerEdit_Gain():
        return gain(_that.db);
      case BridgeLayerEdit_ResetLevel():
        return resetLevel(_that.pan, _that.frame);
      case BridgeLayerEdit_Duck():
        return duck(_that.value);
      case BridgeLayerEdit_Output():
        return output(_that.bus);
      case BridgeLayerEdit_Send():
        return send(_that.bus, _that.enabled);
      case BridgeLayerEdit_MuteSend():
        return muteSend(_that.bus, _that.muted);
      case BridgeLayerEdit_Retime():
        return retime(_that.enabled);
      case BridgeLayerEdit_RetimeMaps():
        return retimeMaps(_that.maps);
      case BridgeLayerEdit_Stretch():
        return stretch(_that.speedPercent);
      case BridgeLayerEdit_Freeze():
        return freeze(_that.frame, _that.holdFrames);
      case BridgeLayerEdit_Interpolation():
        return interpolation(_that.value);
    }
  }

  /// A variant of `when` that fallback to returning `null`
  ///
  /// It is equivalent to doing:
  /// ```dart
  /// switch (sealedClass) {
  ///   case Subclass(:final field):
  ///     return ...;
  ///   case _:
  ///     return null;
  /// }
  /// ```

  @optionalTypeArgs
  TResult? whenOrNull<TResult extends Object?>({
    TResult? Function()? duplicate,
    TResult? Function(ItemReference item)? replaceSource,
    TResult? Function()? remove,
    TResult? Function(List<String> documents, int? atFrame)? paste,
    TResult? Function(int? row)? newBus,
    TResult? Function(String name)? effect,
    TResult? Function(int value)? label,
    TResult? Function(BridgeLayerSwitch which, bool enabled)? switch_,
    TResult? Function(BridgeAudioChannelLayout layout)? channels,
    TResult? Function(BridgeAutomationMode mode)? automation,
    TResult? Function(bool enabled)? soloSafe,
    TResult? Function(double db)? gain,
    TResult? Function(bool pan, int frame)? resetLevel,
    TResult? Function(BridgeDuck? value)? duck,
    TResult? Function(UuidValue? bus)? output,
    TResult? Function(UuidValue bus, bool enabled)? send,
    TResult? Function(UuidValue bus, bool muted)? muteSend,
    TResult? Function(bool enabled)? retime,
    TResult? Function(List<(UuidValue, BridgeScalar)> maps)? retimeMaps,
    TResult? Function(double speedPercent)? stretch,
    TResult? Function(int frame, int holdFrames)? freeze,
    TResult? Function(BridgeRetimeInterp value)? interpolation,
  }) {
    final _that = this;
    switch (_that) {
      case BridgeLayerEdit_Duplicate() when duplicate != null:
        return duplicate();
      case BridgeLayerEdit_ReplaceSource() when replaceSource != null:
        return replaceSource(_that.item);
      case BridgeLayerEdit_Remove() when remove != null:
        return remove();
      case BridgeLayerEdit_Paste() when paste != null:
        return paste(_that.documents, _that.atFrame);
      case BridgeLayerEdit_NewBus() when newBus != null:
        return newBus(_that.row);
      case BridgeLayerEdit_Effect() when effect != null:
        return effect(_that.name);
      case BridgeLayerEdit_Label() when label != null:
        return label(_that.value);
      case BridgeLayerEdit_Switch() when switch_ != null:
        return switch_(_that.which, _that.enabled);
      case BridgeLayerEdit_Channels() when channels != null:
        return channels(_that.layout);
      case BridgeLayerEdit_Automation() when automation != null:
        return automation(_that.mode);
      case BridgeLayerEdit_SoloSafe() when soloSafe != null:
        return soloSafe(_that.enabled);
      case BridgeLayerEdit_Gain() when gain != null:
        return gain(_that.db);
      case BridgeLayerEdit_ResetLevel() when resetLevel != null:
        return resetLevel(_that.pan, _that.frame);
      case BridgeLayerEdit_Duck() when duck != null:
        return duck(_that.value);
      case BridgeLayerEdit_Output() when output != null:
        return output(_that.bus);
      case BridgeLayerEdit_Send() when send != null:
        return send(_that.bus, _that.enabled);
      case BridgeLayerEdit_MuteSend() when muteSend != null:
        return muteSend(_that.bus, _that.muted);
      case BridgeLayerEdit_Retime() when retime != null:
        return retime(_that.enabled);
      case BridgeLayerEdit_RetimeMaps() when retimeMaps != null:
        return retimeMaps(_that.maps);
      case BridgeLayerEdit_Stretch() when stretch != null:
        return stretch(_that.speedPercent);
      case BridgeLayerEdit_Freeze() when freeze != null:
        return freeze(_that.frame, _that.holdFrames);
      case BridgeLayerEdit_Interpolation() when interpolation != null:
        return interpolation(_that.value);
      case _:
        return null;
    }
  }
}

/// @nodoc

class BridgeLayerEdit_Duplicate extends BridgeLayerEdit {
  const BridgeLayerEdit_Duplicate() : super._();

  @override
  bool operator ==(Object other) {
    return identical(this, other) ||
        (other.runtimeType == runtimeType &&
            other is BridgeLayerEdit_Duplicate);
  }

  @override
  int get hashCode => runtimeType.hashCode;

  @override
  String toString() {
    return 'BridgeLayerEdit.duplicate()';
  }
}

/// @nodoc

class BridgeLayerEdit_ReplaceSource extends BridgeLayerEdit {
  const BridgeLayerEdit_ReplaceSource({required this.item}) : super._();

  final ItemReference item;

  /// Create a copy of BridgeLayerEdit
  /// with the given fields replaced by the non-null parameter values.
  @JsonKey(includeFromJson: false, includeToJson: false)
  @pragma('vm:prefer-inline')
  $BridgeLayerEdit_ReplaceSourceCopyWith<BridgeLayerEdit_ReplaceSource>
      get copyWith => _$BridgeLayerEdit_ReplaceSourceCopyWithImpl<
          BridgeLayerEdit_ReplaceSource>(this, _$identity);

  @override
  bool operator ==(Object other) {
    return identical(this, other) ||
        (other.runtimeType == runtimeType &&
            other is BridgeLayerEdit_ReplaceSource &&
            (identical(other.item, item) || other.item == item));
  }

  @override
  int get hashCode => Object.hash(runtimeType, item);

  @override
  String toString() {
    return 'BridgeLayerEdit.replaceSource(item: $item)';
  }
}

/// @nodoc
abstract mixin class $BridgeLayerEdit_ReplaceSourceCopyWith<$Res>
    implements $BridgeLayerEditCopyWith<$Res> {
  factory $BridgeLayerEdit_ReplaceSourceCopyWith(
          BridgeLayerEdit_ReplaceSource value,
          $Res Function(BridgeLayerEdit_ReplaceSource) _then) =
      _$BridgeLayerEdit_ReplaceSourceCopyWithImpl;
  @useResult
  $Res call({ItemReference item});

  $ItemReferenceCopyWith<$Res> get item;
}

/// @nodoc
class _$BridgeLayerEdit_ReplaceSourceCopyWithImpl<$Res>
    implements $BridgeLayerEdit_ReplaceSourceCopyWith<$Res> {
  _$BridgeLayerEdit_ReplaceSourceCopyWithImpl(this._self, this._then);

  final BridgeLayerEdit_ReplaceSource _self;
  final $Res Function(BridgeLayerEdit_ReplaceSource) _then;

  /// Create a copy of BridgeLayerEdit
  /// with the given fields replaced by the non-null parameter values.
  @pragma('vm:prefer-inline')
  $Res call({
    Object? item = null,
  }) {
    return _then(BridgeLayerEdit_ReplaceSource(
      item: null == item
          ? _self.item
          : item // ignore: cast_nullable_to_non_nullable
              as ItemReference,
    ));
  }

  /// Create a copy of BridgeLayerEdit
  /// with the given fields replaced by the non-null parameter values.
  @override
  @pragma('vm:prefer-inline')
  $ItemReferenceCopyWith<$Res> get item {
    return $ItemReferenceCopyWith<$Res>(_self.item, (value) {
      return _then(_self.copyWith(item: value));
    });
  }
}

/// @nodoc

class BridgeLayerEdit_Remove extends BridgeLayerEdit {
  const BridgeLayerEdit_Remove() : super._();

  @override
  bool operator ==(Object other) {
    return identical(this, other) ||
        (other.runtimeType == runtimeType && other is BridgeLayerEdit_Remove);
  }

  @override
  int get hashCode => runtimeType.hashCode;

  @override
  String toString() {
    return 'BridgeLayerEdit.remove()';
  }
}

/// @nodoc

class BridgeLayerEdit_Paste extends BridgeLayerEdit {
  const BridgeLayerEdit_Paste(
      {required final List<String> documents, this.atFrame})
      : _documents = documents,
        super._();

  final List<String> _documents;
  List<String> get documents {
    if (_documents is EqualUnmodifiableListView) return _documents;
    // ignore: implicit_dynamic_type
    return EqualUnmodifiableListView(_documents);
  }

  final int? atFrame;

  /// Create a copy of BridgeLayerEdit
  /// with the given fields replaced by the non-null parameter values.
  @JsonKey(includeFromJson: false, includeToJson: false)
  @pragma('vm:prefer-inline')
  $BridgeLayerEdit_PasteCopyWith<BridgeLayerEdit_Paste> get copyWith =>
      _$BridgeLayerEdit_PasteCopyWithImpl<BridgeLayerEdit_Paste>(
          this, _$identity);

  @override
  bool operator ==(Object other) {
    return identical(this, other) ||
        (other.runtimeType == runtimeType &&
            other is BridgeLayerEdit_Paste &&
            const DeepCollectionEquality()
                .equals(other._documents, _documents) &&
            (identical(other.atFrame, atFrame) || other.atFrame == atFrame));
  }

  @override
  int get hashCode => Object.hash(
      runtimeType, const DeepCollectionEquality().hash(_documents), atFrame);

  @override
  String toString() {
    return 'BridgeLayerEdit.paste(documents: $documents, atFrame: $atFrame)';
  }
}

/// @nodoc
abstract mixin class $BridgeLayerEdit_PasteCopyWith<$Res>
    implements $BridgeLayerEditCopyWith<$Res> {
  factory $BridgeLayerEdit_PasteCopyWith(BridgeLayerEdit_Paste value,
          $Res Function(BridgeLayerEdit_Paste) _then) =
      _$BridgeLayerEdit_PasteCopyWithImpl;
  @useResult
  $Res call({List<String> documents, int? atFrame});
}

/// @nodoc
class _$BridgeLayerEdit_PasteCopyWithImpl<$Res>
    implements $BridgeLayerEdit_PasteCopyWith<$Res> {
  _$BridgeLayerEdit_PasteCopyWithImpl(this._self, this._then);

  final BridgeLayerEdit_Paste _self;
  final $Res Function(BridgeLayerEdit_Paste) _then;

  /// Create a copy of BridgeLayerEdit
  /// with the given fields replaced by the non-null parameter values.
  @pragma('vm:prefer-inline')
  $Res call({
    Object? documents = null,
    Object? atFrame = freezed,
  }) {
    return _then(BridgeLayerEdit_Paste(
      documents: null == documents
          ? _self._documents
          : documents // ignore: cast_nullable_to_non_nullable
              as List<String>,
      atFrame: freezed == atFrame
          ? _self.atFrame
          : atFrame // ignore: cast_nullable_to_non_nullable
              as int?,
    ));
  }
}

/// @nodoc

class BridgeLayerEdit_NewBus extends BridgeLayerEdit {
  const BridgeLayerEdit_NewBus({this.row}) : super._();

  final int? row;

  /// Create a copy of BridgeLayerEdit
  /// with the given fields replaced by the non-null parameter values.
  @JsonKey(includeFromJson: false, includeToJson: false)
  @pragma('vm:prefer-inline')
  $BridgeLayerEdit_NewBusCopyWith<BridgeLayerEdit_NewBus> get copyWith =>
      _$BridgeLayerEdit_NewBusCopyWithImpl<BridgeLayerEdit_NewBus>(
          this, _$identity);

  @override
  bool operator ==(Object other) {
    return identical(this, other) ||
        (other.runtimeType == runtimeType &&
            other is BridgeLayerEdit_NewBus &&
            (identical(other.row, row) || other.row == row));
  }

  @override
  int get hashCode => Object.hash(runtimeType, row);

  @override
  String toString() {
    return 'BridgeLayerEdit.newBus(row: $row)';
  }
}

/// @nodoc
abstract mixin class $BridgeLayerEdit_NewBusCopyWith<$Res>
    implements $BridgeLayerEditCopyWith<$Res> {
  factory $BridgeLayerEdit_NewBusCopyWith(BridgeLayerEdit_NewBus value,
          $Res Function(BridgeLayerEdit_NewBus) _then) =
      _$BridgeLayerEdit_NewBusCopyWithImpl;
  @useResult
  $Res call({int? row});
}

/// @nodoc
class _$BridgeLayerEdit_NewBusCopyWithImpl<$Res>
    implements $BridgeLayerEdit_NewBusCopyWith<$Res> {
  _$BridgeLayerEdit_NewBusCopyWithImpl(this._self, this._then);

  final BridgeLayerEdit_NewBus _self;
  final $Res Function(BridgeLayerEdit_NewBus) _then;

  /// Create a copy of BridgeLayerEdit
  /// with the given fields replaced by the non-null parameter values.
  @pragma('vm:prefer-inline')
  $Res call({
    Object? row = freezed,
  }) {
    return _then(BridgeLayerEdit_NewBus(
      row: freezed == row
          ? _self.row
          : row // ignore: cast_nullable_to_non_nullable
              as int?,
    ));
  }
}

/// @nodoc

class BridgeLayerEdit_Effect extends BridgeLayerEdit {
  const BridgeLayerEdit_Effect({required this.name}) : super._();

  final String name;

  /// Create a copy of BridgeLayerEdit
  /// with the given fields replaced by the non-null parameter values.
  @JsonKey(includeFromJson: false, includeToJson: false)
  @pragma('vm:prefer-inline')
  $BridgeLayerEdit_EffectCopyWith<BridgeLayerEdit_Effect> get copyWith =>
      _$BridgeLayerEdit_EffectCopyWithImpl<BridgeLayerEdit_Effect>(
          this, _$identity);

  @override
  bool operator ==(Object other) {
    return identical(this, other) ||
        (other.runtimeType == runtimeType &&
            other is BridgeLayerEdit_Effect &&
            (identical(other.name, name) || other.name == name));
  }

  @override
  int get hashCode => Object.hash(runtimeType, name);

  @override
  String toString() {
    return 'BridgeLayerEdit.effect(name: $name)';
  }
}

/// @nodoc
abstract mixin class $BridgeLayerEdit_EffectCopyWith<$Res>
    implements $BridgeLayerEditCopyWith<$Res> {
  factory $BridgeLayerEdit_EffectCopyWith(BridgeLayerEdit_Effect value,
          $Res Function(BridgeLayerEdit_Effect) _then) =
      _$BridgeLayerEdit_EffectCopyWithImpl;
  @useResult
  $Res call({String name});
}

/// @nodoc
class _$BridgeLayerEdit_EffectCopyWithImpl<$Res>
    implements $BridgeLayerEdit_EffectCopyWith<$Res> {
  _$BridgeLayerEdit_EffectCopyWithImpl(this._self, this._then);

  final BridgeLayerEdit_Effect _self;
  final $Res Function(BridgeLayerEdit_Effect) _then;

  /// Create a copy of BridgeLayerEdit
  /// with the given fields replaced by the non-null parameter values.
  @pragma('vm:prefer-inline')
  $Res call({
    Object? name = null,
  }) {
    return _then(BridgeLayerEdit_Effect(
      name: null == name
          ? _self.name
          : name // ignore: cast_nullable_to_non_nullable
              as String,
    ));
  }
}

/// @nodoc

class BridgeLayerEdit_Label extends BridgeLayerEdit {
  const BridgeLayerEdit_Label({required this.value}) : super._();

  final int value;

  /// Create a copy of BridgeLayerEdit
  /// with the given fields replaced by the non-null parameter values.
  @JsonKey(includeFromJson: false, includeToJson: false)
  @pragma('vm:prefer-inline')
  $BridgeLayerEdit_LabelCopyWith<BridgeLayerEdit_Label> get copyWith =>
      _$BridgeLayerEdit_LabelCopyWithImpl<BridgeLayerEdit_Label>(
          this, _$identity);

  @override
  bool operator ==(Object other) {
    return identical(this, other) ||
        (other.runtimeType == runtimeType &&
            other is BridgeLayerEdit_Label &&
            (identical(other.value, value) || other.value == value));
  }

  @override
  int get hashCode => Object.hash(runtimeType, value);

  @override
  String toString() {
    return 'BridgeLayerEdit.label(value: $value)';
  }
}

/// @nodoc
abstract mixin class $BridgeLayerEdit_LabelCopyWith<$Res>
    implements $BridgeLayerEditCopyWith<$Res> {
  factory $BridgeLayerEdit_LabelCopyWith(BridgeLayerEdit_Label value,
          $Res Function(BridgeLayerEdit_Label) _then) =
      _$BridgeLayerEdit_LabelCopyWithImpl;
  @useResult
  $Res call({int value});
}

/// @nodoc
class _$BridgeLayerEdit_LabelCopyWithImpl<$Res>
    implements $BridgeLayerEdit_LabelCopyWith<$Res> {
  _$BridgeLayerEdit_LabelCopyWithImpl(this._self, this._then);

  final BridgeLayerEdit_Label _self;
  final $Res Function(BridgeLayerEdit_Label) _then;

  /// Create a copy of BridgeLayerEdit
  /// with the given fields replaced by the non-null parameter values.
  @pragma('vm:prefer-inline')
  $Res call({
    Object? value = null,
  }) {
    return _then(BridgeLayerEdit_Label(
      value: null == value
          ? _self.value
          : value // ignore: cast_nullable_to_non_nullable
              as int,
    ));
  }
}

/// @nodoc

class BridgeLayerEdit_Switch extends BridgeLayerEdit {
  const BridgeLayerEdit_Switch({required this.which, required this.enabled})
      : super._();

  final BridgeLayerSwitch which;
  final bool enabled;

  /// Create a copy of BridgeLayerEdit
  /// with the given fields replaced by the non-null parameter values.
  @JsonKey(includeFromJson: false, includeToJson: false)
  @pragma('vm:prefer-inline')
  $BridgeLayerEdit_SwitchCopyWith<BridgeLayerEdit_Switch> get copyWith =>
      _$BridgeLayerEdit_SwitchCopyWithImpl<BridgeLayerEdit_Switch>(
          this, _$identity);

  @override
  bool operator ==(Object other) {
    return identical(this, other) ||
        (other.runtimeType == runtimeType &&
            other is BridgeLayerEdit_Switch &&
            (identical(other.which, which) || other.which == which) &&
            (identical(other.enabled, enabled) || other.enabled == enabled));
  }

  @override
  int get hashCode => Object.hash(runtimeType, which, enabled);

  @override
  String toString() {
    return 'BridgeLayerEdit.switch_(which: $which, enabled: $enabled)';
  }
}

/// @nodoc
abstract mixin class $BridgeLayerEdit_SwitchCopyWith<$Res>
    implements $BridgeLayerEditCopyWith<$Res> {
  factory $BridgeLayerEdit_SwitchCopyWith(BridgeLayerEdit_Switch value,
          $Res Function(BridgeLayerEdit_Switch) _then) =
      _$BridgeLayerEdit_SwitchCopyWithImpl;
  @useResult
  $Res call({BridgeLayerSwitch which, bool enabled});
}

/// @nodoc
class _$BridgeLayerEdit_SwitchCopyWithImpl<$Res>
    implements $BridgeLayerEdit_SwitchCopyWith<$Res> {
  _$BridgeLayerEdit_SwitchCopyWithImpl(this._self, this._then);

  final BridgeLayerEdit_Switch _self;
  final $Res Function(BridgeLayerEdit_Switch) _then;

  /// Create a copy of BridgeLayerEdit
  /// with the given fields replaced by the non-null parameter values.
  @pragma('vm:prefer-inline')
  $Res call({
    Object? which = null,
    Object? enabled = null,
  }) {
    return _then(BridgeLayerEdit_Switch(
      which: null == which
          ? _self.which
          : which // ignore: cast_nullable_to_non_nullable
              as BridgeLayerSwitch,
      enabled: null == enabled
          ? _self.enabled
          : enabled // ignore: cast_nullable_to_non_nullable
              as bool,
    ));
  }
}

/// @nodoc

class BridgeLayerEdit_Channels extends BridgeLayerEdit {
  const BridgeLayerEdit_Channels({required this.layout}) : super._();

  final BridgeAudioChannelLayout layout;

  /// Create a copy of BridgeLayerEdit
  /// with the given fields replaced by the non-null parameter values.
  @JsonKey(includeFromJson: false, includeToJson: false)
  @pragma('vm:prefer-inline')
  $BridgeLayerEdit_ChannelsCopyWith<BridgeLayerEdit_Channels> get copyWith =>
      _$BridgeLayerEdit_ChannelsCopyWithImpl<BridgeLayerEdit_Channels>(
          this, _$identity);

  @override
  bool operator ==(Object other) {
    return identical(this, other) ||
        (other.runtimeType == runtimeType &&
            other is BridgeLayerEdit_Channels &&
            (identical(other.layout, layout) || other.layout == layout));
  }

  @override
  int get hashCode => Object.hash(runtimeType, layout);

  @override
  String toString() {
    return 'BridgeLayerEdit.channels(layout: $layout)';
  }
}

/// @nodoc
abstract mixin class $BridgeLayerEdit_ChannelsCopyWith<$Res>
    implements $BridgeLayerEditCopyWith<$Res> {
  factory $BridgeLayerEdit_ChannelsCopyWith(BridgeLayerEdit_Channels value,
          $Res Function(BridgeLayerEdit_Channels) _then) =
      _$BridgeLayerEdit_ChannelsCopyWithImpl;
  @useResult
  $Res call({BridgeAudioChannelLayout layout});
}

/// @nodoc
class _$BridgeLayerEdit_ChannelsCopyWithImpl<$Res>
    implements $BridgeLayerEdit_ChannelsCopyWith<$Res> {
  _$BridgeLayerEdit_ChannelsCopyWithImpl(this._self, this._then);

  final BridgeLayerEdit_Channels _self;
  final $Res Function(BridgeLayerEdit_Channels) _then;

  /// Create a copy of BridgeLayerEdit
  /// with the given fields replaced by the non-null parameter values.
  @pragma('vm:prefer-inline')
  $Res call({
    Object? layout = null,
  }) {
    return _then(BridgeLayerEdit_Channels(
      layout: null == layout
          ? _self.layout
          : layout // ignore: cast_nullable_to_non_nullable
              as BridgeAudioChannelLayout,
    ));
  }
}

/// @nodoc

class BridgeLayerEdit_Automation extends BridgeLayerEdit {
  const BridgeLayerEdit_Automation({required this.mode}) : super._();

  final BridgeAutomationMode mode;

  /// Create a copy of BridgeLayerEdit
  /// with the given fields replaced by the non-null parameter values.
  @JsonKey(includeFromJson: false, includeToJson: false)
  @pragma('vm:prefer-inline')
  $BridgeLayerEdit_AutomationCopyWith<BridgeLayerEdit_Automation>
      get copyWith =>
          _$BridgeLayerEdit_AutomationCopyWithImpl<BridgeLayerEdit_Automation>(
              this, _$identity);

  @override
  bool operator ==(Object other) {
    return identical(this, other) ||
        (other.runtimeType == runtimeType &&
            other is BridgeLayerEdit_Automation &&
            (identical(other.mode, mode) || other.mode == mode));
  }

  @override
  int get hashCode => Object.hash(runtimeType, mode);

  @override
  String toString() {
    return 'BridgeLayerEdit.automation(mode: $mode)';
  }
}

/// @nodoc
abstract mixin class $BridgeLayerEdit_AutomationCopyWith<$Res>
    implements $BridgeLayerEditCopyWith<$Res> {
  factory $BridgeLayerEdit_AutomationCopyWith(BridgeLayerEdit_Automation value,
          $Res Function(BridgeLayerEdit_Automation) _then) =
      _$BridgeLayerEdit_AutomationCopyWithImpl;
  @useResult
  $Res call({BridgeAutomationMode mode});
}

/// @nodoc
class _$BridgeLayerEdit_AutomationCopyWithImpl<$Res>
    implements $BridgeLayerEdit_AutomationCopyWith<$Res> {
  _$BridgeLayerEdit_AutomationCopyWithImpl(this._self, this._then);

  final BridgeLayerEdit_Automation _self;
  final $Res Function(BridgeLayerEdit_Automation) _then;

  /// Create a copy of BridgeLayerEdit
  /// with the given fields replaced by the non-null parameter values.
  @pragma('vm:prefer-inline')
  $Res call({
    Object? mode = null,
  }) {
    return _then(BridgeLayerEdit_Automation(
      mode: null == mode
          ? _self.mode
          : mode // ignore: cast_nullable_to_non_nullable
              as BridgeAutomationMode,
    ));
  }
}

/// @nodoc

class BridgeLayerEdit_SoloSafe extends BridgeLayerEdit {
  const BridgeLayerEdit_SoloSafe({required this.enabled}) : super._();

  final bool enabled;

  /// Create a copy of BridgeLayerEdit
  /// with the given fields replaced by the non-null parameter values.
  @JsonKey(includeFromJson: false, includeToJson: false)
  @pragma('vm:prefer-inline')
  $BridgeLayerEdit_SoloSafeCopyWith<BridgeLayerEdit_SoloSafe> get copyWith =>
      _$BridgeLayerEdit_SoloSafeCopyWithImpl<BridgeLayerEdit_SoloSafe>(
          this, _$identity);

  @override
  bool operator ==(Object other) {
    return identical(this, other) ||
        (other.runtimeType == runtimeType &&
            other is BridgeLayerEdit_SoloSafe &&
            (identical(other.enabled, enabled) || other.enabled == enabled));
  }

  @override
  int get hashCode => Object.hash(runtimeType, enabled);

  @override
  String toString() {
    return 'BridgeLayerEdit.soloSafe(enabled: $enabled)';
  }
}

/// @nodoc
abstract mixin class $BridgeLayerEdit_SoloSafeCopyWith<$Res>
    implements $BridgeLayerEditCopyWith<$Res> {
  factory $BridgeLayerEdit_SoloSafeCopyWith(BridgeLayerEdit_SoloSafe value,
          $Res Function(BridgeLayerEdit_SoloSafe) _then) =
      _$BridgeLayerEdit_SoloSafeCopyWithImpl;
  @useResult
  $Res call({bool enabled});
}

/// @nodoc
class _$BridgeLayerEdit_SoloSafeCopyWithImpl<$Res>
    implements $BridgeLayerEdit_SoloSafeCopyWith<$Res> {
  _$BridgeLayerEdit_SoloSafeCopyWithImpl(this._self, this._then);

  final BridgeLayerEdit_SoloSafe _self;
  final $Res Function(BridgeLayerEdit_SoloSafe) _then;

  /// Create a copy of BridgeLayerEdit
  /// with the given fields replaced by the non-null parameter values.
  @pragma('vm:prefer-inline')
  $Res call({
    Object? enabled = null,
  }) {
    return _then(BridgeLayerEdit_SoloSafe(
      enabled: null == enabled
          ? _self.enabled
          : enabled // ignore: cast_nullable_to_non_nullable
              as bool,
    ));
  }
}

/// @nodoc

class BridgeLayerEdit_Gain extends BridgeLayerEdit {
  const BridgeLayerEdit_Gain({required this.db}) : super._();

  final double db;

  /// Create a copy of BridgeLayerEdit
  /// with the given fields replaced by the non-null parameter values.
  @JsonKey(includeFromJson: false, includeToJson: false)
  @pragma('vm:prefer-inline')
  $BridgeLayerEdit_GainCopyWith<BridgeLayerEdit_Gain> get copyWith =>
      _$BridgeLayerEdit_GainCopyWithImpl<BridgeLayerEdit_Gain>(
          this, _$identity);

  @override
  bool operator ==(Object other) {
    return identical(this, other) ||
        (other.runtimeType == runtimeType &&
            other is BridgeLayerEdit_Gain &&
            (identical(other.db, db) || other.db == db));
  }

  @override
  int get hashCode => Object.hash(runtimeType, db);

  @override
  String toString() {
    return 'BridgeLayerEdit.gain(db: $db)';
  }
}

/// @nodoc
abstract mixin class $BridgeLayerEdit_GainCopyWith<$Res>
    implements $BridgeLayerEditCopyWith<$Res> {
  factory $BridgeLayerEdit_GainCopyWith(BridgeLayerEdit_Gain value,
          $Res Function(BridgeLayerEdit_Gain) _then) =
      _$BridgeLayerEdit_GainCopyWithImpl;
  @useResult
  $Res call({double db});
}

/// @nodoc
class _$BridgeLayerEdit_GainCopyWithImpl<$Res>
    implements $BridgeLayerEdit_GainCopyWith<$Res> {
  _$BridgeLayerEdit_GainCopyWithImpl(this._self, this._then);

  final BridgeLayerEdit_Gain _self;
  final $Res Function(BridgeLayerEdit_Gain) _then;

  /// Create a copy of BridgeLayerEdit
  /// with the given fields replaced by the non-null parameter values.
  @pragma('vm:prefer-inline')
  $Res call({
    Object? db = null,
  }) {
    return _then(BridgeLayerEdit_Gain(
      db: null == db
          ? _self.db
          : db // ignore: cast_nullable_to_non_nullable
              as double,
    ));
  }
}

/// @nodoc

class BridgeLayerEdit_ResetLevel extends BridgeLayerEdit {
  const BridgeLayerEdit_ResetLevel({required this.pan, required this.frame})
      : super._();

  final bool pan;
  final int frame;

  /// Create a copy of BridgeLayerEdit
  /// with the given fields replaced by the non-null parameter values.
  @JsonKey(includeFromJson: false, includeToJson: false)
  @pragma('vm:prefer-inline')
  $BridgeLayerEdit_ResetLevelCopyWith<BridgeLayerEdit_ResetLevel>
      get copyWith =>
          _$BridgeLayerEdit_ResetLevelCopyWithImpl<BridgeLayerEdit_ResetLevel>(
              this, _$identity);

  @override
  bool operator ==(Object other) {
    return identical(this, other) ||
        (other.runtimeType == runtimeType &&
            other is BridgeLayerEdit_ResetLevel &&
            (identical(other.pan, pan) || other.pan == pan) &&
            (identical(other.frame, frame) || other.frame == frame));
  }

  @override
  int get hashCode => Object.hash(runtimeType, pan, frame);

  @override
  String toString() {
    return 'BridgeLayerEdit.resetLevel(pan: $pan, frame: $frame)';
  }
}

/// @nodoc
abstract mixin class $BridgeLayerEdit_ResetLevelCopyWith<$Res>
    implements $BridgeLayerEditCopyWith<$Res> {
  factory $BridgeLayerEdit_ResetLevelCopyWith(BridgeLayerEdit_ResetLevel value,
          $Res Function(BridgeLayerEdit_ResetLevel) _then) =
      _$BridgeLayerEdit_ResetLevelCopyWithImpl;
  @useResult
  $Res call({bool pan, int frame});
}

/// @nodoc
class _$BridgeLayerEdit_ResetLevelCopyWithImpl<$Res>
    implements $BridgeLayerEdit_ResetLevelCopyWith<$Res> {
  _$BridgeLayerEdit_ResetLevelCopyWithImpl(this._self, this._then);

  final BridgeLayerEdit_ResetLevel _self;
  final $Res Function(BridgeLayerEdit_ResetLevel) _then;

  /// Create a copy of BridgeLayerEdit
  /// with the given fields replaced by the non-null parameter values.
  @pragma('vm:prefer-inline')
  $Res call({
    Object? pan = null,
    Object? frame = null,
  }) {
    return _then(BridgeLayerEdit_ResetLevel(
      pan: null == pan
          ? _self.pan
          : pan // ignore: cast_nullable_to_non_nullable
              as bool,
      frame: null == frame
          ? _self.frame
          : frame // ignore: cast_nullable_to_non_nullable
              as int,
    ));
  }
}

/// @nodoc

class BridgeLayerEdit_Duck extends BridgeLayerEdit {
  const BridgeLayerEdit_Duck({this.value}) : super._();

  final BridgeDuck? value;

  /// Create a copy of BridgeLayerEdit
  /// with the given fields replaced by the non-null parameter values.
  @JsonKey(includeFromJson: false, includeToJson: false)
  @pragma('vm:prefer-inline')
  $BridgeLayerEdit_DuckCopyWith<BridgeLayerEdit_Duck> get copyWith =>
      _$BridgeLayerEdit_DuckCopyWithImpl<BridgeLayerEdit_Duck>(
          this, _$identity);

  @override
  bool operator ==(Object other) {
    return identical(this, other) ||
        (other.runtimeType == runtimeType &&
            other is BridgeLayerEdit_Duck &&
            (identical(other.value, value) || other.value == value));
  }

  @override
  int get hashCode => Object.hash(runtimeType, value);

  @override
  String toString() {
    return 'BridgeLayerEdit.duck(value: $value)';
  }
}

/// @nodoc
abstract mixin class $BridgeLayerEdit_DuckCopyWith<$Res>
    implements $BridgeLayerEditCopyWith<$Res> {
  factory $BridgeLayerEdit_DuckCopyWith(BridgeLayerEdit_Duck value,
          $Res Function(BridgeLayerEdit_Duck) _then) =
      _$BridgeLayerEdit_DuckCopyWithImpl;
  @useResult
  $Res call({BridgeDuck? value});
}

/// @nodoc
class _$BridgeLayerEdit_DuckCopyWithImpl<$Res>
    implements $BridgeLayerEdit_DuckCopyWith<$Res> {
  _$BridgeLayerEdit_DuckCopyWithImpl(this._self, this._then);

  final BridgeLayerEdit_Duck _self;
  final $Res Function(BridgeLayerEdit_Duck) _then;

  /// Create a copy of BridgeLayerEdit
  /// with the given fields replaced by the non-null parameter values.
  @pragma('vm:prefer-inline')
  $Res call({
    Object? value = freezed,
  }) {
    return _then(BridgeLayerEdit_Duck(
      value: freezed == value
          ? _self.value
          : value // ignore: cast_nullable_to_non_nullable
              as BridgeDuck?,
    ));
  }
}

/// @nodoc

class BridgeLayerEdit_Output extends BridgeLayerEdit {
  const BridgeLayerEdit_Output({this.bus}) : super._();

  final UuidValue? bus;

  /// Create a copy of BridgeLayerEdit
  /// with the given fields replaced by the non-null parameter values.
  @JsonKey(includeFromJson: false, includeToJson: false)
  @pragma('vm:prefer-inline')
  $BridgeLayerEdit_OutputCopyWith<BridgeLayerEdit_Output> get copyWith =>
      _$BridgeLayerEdit_OutputCopyWithImpl<BridgeLayerEdit_Output>(
          this, _$identity);

  @override
  bool operator ==(Object other) {
    return identical(this, other) ||
        (other.runtimeType == runtimeType &&
            other is BridgeLayerEdit_Output &&
            (identical(other.bus, bus) || other.bus == bus));
  }

  @override
  int get hashCode => Object.hash(runtimeType, bus);

  @override
  String toString() {
    return 'BridgeLayerEdit.output(bus: $bus)';
  }
}

/// @nodoc
abstract mixin class $BridgeLayerEdit_OutputCopyWith<$Res>
    implements $BridgeLayerEditCopyWith<$Res> {
  factory $BridgeLayerEdit_OutputCopyWith(BridgeLayerEdit_Output value,
          $Res Function(BridgeLayerEdit_Output) _then) =
      _$BridgeLayerEdit_OutputCopyWithImpl;
  @useResult
  $Res call({UuidValue? bus});
}

/// @nodoc
class _$BridgeLayerEdit_OutputCopyWithImpl<$Res>
    implements $BridgeLayerEdit_OutputCopyWith<$Res> {
  _$BridgeLayerEdit_OutputCopyWithImpl(this._self, this._then);

  final BridgeLayerEdit_Output _self;
  final $Res Function(BridgeLayerEdit_Output) _then;

  /// Create a copy of BridgeLayerEdit
  /// with the given fields replaced by the non-null parameter values.
  @pragma('vm:prefer-inline')
  $Res call({
    Object? bus = freezed,
  }) {
    return _then(BridgeLayerEdit_Output(
      bus: freezed == bus
          ? _self.bus
          : bus // ignore: cast_nullable_to_non_nullable
              as UuidValue?,
    ));
  }
}

/// @nodoc

class BridgeLayerEdit_Send extends BridgeLayerEdit {
  const BridgeLayerEdit_Send({required this.bus, required this.enabled})
      : super._();

  final UuidValue bus;
  final bool enabled;

  /// Create a copy of BridgeLayerEdit
  /// with the given fields replaced by the non-null parameter values.
  @JsonKey(includeFromJson: false, includeToJson: false)
  @pragma('vm:prefer-inline')
  $BridgeLayerEdit_SendCopyWith<BridgeLayerEdit_Send> get copyWith =>
      _$BridgeLayerEdit_SendCopyWithImpl<BridgeLayerEdit_Send>(
          this, _$identity);

  @override
  bool operator ==(Object other) {
    return identical(this, other) ||
        (other.runtimeType == runtimeType &&
            other is BridgeLayerEdit_Send &&
            (identical(other.bus, bus) || other.bus == bus) &&
            (identical(other.enabled, enabled) || other.enabled == enabled));
  }

  @override
  int get hashCode => Object.hash(runtimeType, bus, enabled);

  @override
  String toString() {
    return 'BridgeLayerEdit.send(bus: $bus, enabled: $enabled)';
  }
}

/// @nodoc
abstract mixin class $BridgeLayerEdit_SendCopyWith<$Res>
    implements $BridgeLayerEditCopyWith<$Res> {
  factory $BridgeLayerEdit_SendCopyWith(BridgeLayerEdit_Send value,
          $Res Function(BridgeLayerEdit_Send) _then) =
      _$BridgeLayerEdit_SendCopyWithImpl;
  @useResult
  $Res call({UuidValue bus, bool enabled});
}

/// @nodoc
class _$BridgeLayerEdit_SendCopyWithImpl<$Res>
    implements $BridgeLayerEdit_SendCopyWith<$Res> {
  _$BridgeLayerEdit_SendCopyWithImpl(this._self, this._then);

  final BridgeLayerEdit_Send _self;
  final $Res Function(BridgeLayerEdit_Send) _then;

  /// Create a copy of BridgeLayerEdit
  /// with the given fields replaced by the non-null parameter values.
  @pragma('vm:prefer-inline')
  $Res call({
    Object? bus = null,
    Object? enabled = null,
  }) {
    return _then(BridgeLayerEdit_Send(
      bus: null == bus
          ? _self.bus
          : bus // ignore: cast_nullable_to_non_nullable
              as UuidValue,
      enabled: null == enabled
          ? _self.enabled
          : enabled // ignore: cast_nullable_to_non_nullable
              as bool,
    ));
  }
}

/// @nodoc

class BridgeLayerEdit_MuteSend extends BridgeLayerEdit {
  const BridgeLayerEdit_MuteSend({required this.bus, required this.muted})
      : super._();

  final UuidValue bus;
  final bool muted;

  /// Create a copy of BridgeLayerEdit
  /// with the given fields replaced by the non-null parameter values.
  @JsonKey(includeFromJson: false, includeToJson: false)
  @pragma('vm:prefer-inline')
  $BridgeLayerEdit_MuteSendCopyWith<BridgeLayerEdit_MuteSend> get copyWith =>
      _$BridgeLayerEdit_MuteSendCopyWithImpl<BridgeLayerEdit_MuteSend>(
          this, _$identity);

  @override
  bool operator ==(Object other) {
    return identical(this, other) ||
        (other.runtimeType == runtimeType &&
            other is BridgeLayerEdit_MuteSend &&
            (identical(other.bus, bus) || other.bus == bus) &&
            (identical(other.muted, muted) || other.muted == muted));
  }

  @override
  int get hashCode => Object.hash(runtimeType, bus, muted);

  @override
  String toString() {
    return 'BridgeLayerEdit.muteSend(bus: $bus, muted: $muted)';
  }
}

/// @nodoc
abstract mixin class $BridgeLayerEdit_MuteSendCopyWith<$Res>
    implements $BridgeLayerEditCopyWith<$Res> {
  factory $BridgeLayerEdit_MuteSendCopyWith(BridgeLayerEdit_MuteSend value,
          $Res Function(BridgeLayerEdit_MuteSend) _then) =
      _$BridgeLayerEdit_MuteSendCopyWithImpl;
  @useResult
  $Res call({UuidValue bus, bool muted});
}

/// @nodoc
class _$BridgeLayerEdit_MuteSendCopyWithImpl<$Res>
    implements $BridgeLayerEdit_MuteSendCopyWith<$Res> {
  _$BridgeLayerEdit_MuteSendCopyWithImpl(this._self, this._then);

  final BridgeLayerEdit_MuteSend _self;
  final $Res Function(BridgeLayerEdit_MuteSend) _then;

  /// Create a copy of BridgeLayerEdit
  /// with the given fields replaced by the non-null parameter values.
  @pragma('vm:prefer-inline')
  $Res call({
    Object? bus = null,
    Object? muted = null,
  }) {
    return _then(BridgeLayerEdit_MuteSend(
      bus: null == bus
          ? _self.bus
          : bus // ignore: cast_nullable_to_non_nullable
              as UuidValue,
      muted: null == muted
          ? _self.muted
          : muted // ignore: cast_nullable_to_non_nullable
              as bool,
    ));
  }
}

/// @nodoc

class BridgeLayerEdit_Retime extends BridgeLayerEdit {
  const BridgeLayerEdit_Retime({required this.enabled}) : super._();

  final bool enabled;

  /// Create a copy of BridgeLayerEdit
  /// with the given fields replaced by the non-null parameter values.
  @JsonKey(includeFromJson: false, includeToJson: false)
  @pragma('vm:prefer-inline')
  $BridgeLayerEdit_RetimeCopyWith<BridgeLayerEdit_Retime> get copyWith =>
      _$BridgeLayerEdit_RetimeCopyWithImpl<BridgeLayerEdit_Retime>(
          this, _$identity);

  @override
  bool operator ==(Object other) {
    return identical(this, other) ||
        (other.runtimeType == runtimeType &&
            other is BridgeLayerEdit_Retime &&
            (identical(other.enabled, enabled) || other.enabled == enabled));
  }

  @override
  int get hashCode => Object.hash(runtimeType, enabled);

  @override
  String toString() {
    return 'BridgeLayerEdit.retime(enabled: $enabled)';
  }
}

/// @nodoc
abstract mixin class $BridgeLayerEdit_RetimeCopyWith<$Res>
    implements $BridgeLayerEditCopyWith<$Res> {
  factory $BridgeLayerEdit_RetimeCopyWith(BridgeLayerEdit_Retime value,
          $Res Function(BridgeLayerEdit_Retime) _then) =
      _$BridgeLayerEdit_RetimeCopyWithImpl;
  @useResult
  $Res call({bool enabled});
}

/// @nodoc
class _$BridgeLayerEdit_RetimeCopyWithImpl<$Res>
    implements $BridgeLayerEdit_RetimeCopyWith<$Res> {
  _$BridgeLayerEdit_RetimeCopyWithImpl(this._self, this._then);

  final BridgeLayerEdit_Retime _self;
  final $Res Function(BridgeLayerEdit_Retime) _then;

  /// Create a copy of BridgeLayerEdit
  /// with the given fields replaced by the non-null parameter values.
  @pragma('vm:prefer-inline')
  $Res call({
    Object? enabled = null,
  }) {
    return _then(BridgeLayerEdit_Retime(
      enabled: null == enabled
          ? _self.enabled
          : enabled // ignore: cast_nullable_to_non_nullable
              as bool,
    ));
  }
}

/// @nodoc

class BridgeLayerEdit_RetimeMaps extends BridgeLayerEdit {
  const BridgeLayerEdit_RetimeMaps(
      {required final List<(UuidValue, BridgeScalar)> maps})
      : _maps = maps,
        super._();

  final List<(UuidValue, BridgeScalar)> _maps;
  List<(UuidValue, BridgeScalar)> get maps {
    if (_maps is EqualUnmodifiableListView) return _maps;
    // ignore: implicit_dynamic_type
    return EqualUnmodifiableListView(_maps);
  }

  /// Create a copy of BridgeLayerEdit
  /// with the given fields replaced by the non-null parameter values.
  @JsonKey(includeFromJson: false, includeToJson: false)
  @pragma('vm:prefer-inline')
  $BridgeLayerEdit_RetimeMapsCopyWith<BridgeLayerEdit_RetimeMaps>
      get copyWith =>
          _$BridgeLayerEdit_RetimeMapsCopyWithImpl<BridgeLayerEdit_RetimeMaps>(
              this, _$identity);

  @override
  bool operator ==(Object other) {
    return identical(this, other) ||
        (other.runtimeType == runtimeType &&
            other is BridgeLayerEdit_RetimeMaps &&
            const DeepCollectionEquality().equals(other._maps, _maps));
  }

  @override
  int get hashCode =>
      Object.hash(runtimeType, const DeepCollectionEquality().hash(_maps));

  @override
  String toString() {
    return 'BridgeLayerEdit.retimeMaps(maps: $maps)';
  }
}

/// @nodoc
abstract mixin class $BridgeLayerEdit_RetimeMapsCopyWith<$Res>
    implements $BridgeLayerEditCopyWith<$Res> {
  factory $BridgeLayerEdit_RetimeMapsCopyWith(BridgeLayerEdit_RetimeMaps value,
          $Res Function(BridgeLayerEdit_RetimeMaps) _then) =
      _$BridgeLayerEdit_RetimeMapsCopyWithImpl;
  @useResult
  $Res call({List<(UuidValue, BridgeScalar)> maps});
}

/// @nodoc
class _$BridgeLayerEdit_RetimeMapsCopyWithImpl<$Res>
    implements $BridgeLayerEdit_RetimeMapsCopyWith<$Res> {
  _$BridgeLayerEdit_RetimeMapsCopyWithImpl(this._self, this._then);

  final BridgeLayerEdit_RetimeMaps _self;
  final $Res Function(BridgeLayerEdit_RetimeMaps) _then;

  /// Create a copy of BridgeLayerEdit
  /// with the given fields replaced by the non-null parameter values.
  @pragma('vm:prefer-inline')
  $Res call({
    Object? maps = null,
  }) {
    return _then(BridgeLayerEdit_RetimeMaps(
      maps: null == maps
          ? _self._maps
          : maps // ignore: cast_nullable_to_non_nullable
              as List<(UuidValue, BridgeScalar)>,
    ));
  }
}

/// @nodoc

class BridgeLayerEdit_Stretch extends BridgeLayerEdit {
  const BridgeLayerEdit_Stretch({required this.speedPercent}) : super._();

  final double speedPercent;

  /// Create a copy of BridgeLayerEdit
  /// with the given fields replaced by the non-null parameter values.
  @JsonKey(includeFromJson: false, includeToJson: false)
  @pragma('vm:prefer-inline')
  $BridgeLayerEdit_StretchCopyWith<BridgeLayerEdit_Stretch> get copyWith =>
      _$BridgeLayerEdit_StretchCopyWithImpl<BridgeLayerEdit_Stretch>(
          this, _$identity);

  @override
  bool operator ==(Object other) {
    return identical(this, other) ||
        (other.runtimeType == runtimeType &&
            other is BridgeLayerEdit_Stretch &&
            (identical(other.speedPercent, speedPercent) ||
                other.speedPercent == speedPercent));
  }

  @override
  int get hashCode => Object.hash(runtimeType, speedPercent);

  @override
  String toString() {
    return 'BridgeLayerEdit.stretch(speedPercent: $speedPercent)';
  }
}

/// @nodoc
abstract mixin class $BridgeLayerEdit_StretchCopyWith<$Res>
    implements $BridgeLayerEditCopyWith<$Res> {
  factory $BridgeLayerEdit_StretchCopyWith(BridgeLayerEdit_Stretch value,
          $Res Function(BridgeLayerEdit_Stretch) _then) =
      _$BridgeLayerEdit_StretchCopyWithImpl;
  @useResult
  $Res call({double speedPercent});
}

/// @nodoc
class _$BridgeLayerEdit_StretchCopyWithImpl<$Res>
    implements $BridgeLayerEdit_StretchCopyWith<$Res> {
  _$BridgeLayerEdit_StretchCopyWithImpl(this._self, this._then);

  final BridgeLayerEdit_Stretch _self;
  final $Res Function(BridgeLayerEdit_Stretch) _then;

  /// Create a copy of BridgeLayerEdit
  /// with the given fields replaced by the non-null parameter values.
  @pragma('vm:prefer-inline')
  $Res call({
    Object? speedPercent = null,
  }) {
    return _then(BridgeLayerEdit_Stretch(
      speedPercent: null == speedPercent
          ? _self.speedPercent
          : speedPercent // ignore: cast_nullable_to_non_nullable
              as double,
    ));
  }
}

/// @nodoc

class BridgeLayerEdit_Freeze extends BridgeLayerEdit {
  const BridgeLayerEdit_Freeze({required this.frame, required this.holdFrames})
      : super._();

  final int frame;
  final int holdFrames;

  /// Create a copy of BridgeLayerEdit
  /// with the given fields replaced by the non-null parameter values.
  @JsonKey(includeFromJson: false, includeToJson: false)
  @pragma('vm:prefer-inline')
  $BridgeLayerEdit_FreezeCopyWith<BridgeLayerEdit_Freeze> get copyWith =>
      _$BridgeLayerEdit_FreezeCopyWithImpl<BridgeLayerEdit_Freeze>(
          this, _$identity);

  @override
  bool operator ==(Object other) {
    return identical(this, other) ||
        (other.runtimeType == runtimeType &&
            other is BridgeLayerEdit_Freeze &&
            (identical(other.frame, frame) || other.frame == frame) &&
            (identical(other.holdFrames, holdFrames) ||
                other.holdFrames == holdFrames));
  }

  @override
  int get hashCode => Object.hash(runtimeType, frame, holdFrames);

  @override
  String toString() {
    return 'BridgeLayerEdit.freeze(frame: $frame, holdFrames: $holdFrames)';
  }
}

/// @nodoc
abstract mixin class $BridgeLayerEdit_FreezeCopyWith<$Res>
    implements $BridgeLayerEditCopyWith<$Res> {
  factory $BridgeLayerEdit_FreezeCopyWith(BridgeLayerEdit_Freeze value,
          $Res Function(BridgeLayerEdit_Freeze) _then) =
      _$BridgeLayerEdit_FreezeCopyWithImpl;
  @useResult
  $Res call({int frame, int holdFrames});
}

/// @nodoc
class _$BridgeLayerEdit_FreezeCopyWithImpl<$Res>
    implements $BridgeLayerEdit_FreezeCopyWith<$Res> {
  _$BridgeLayerEdit_FreezeCopyWithImpl(this._self, this._then);

  final BridgeLayerEdit_Freeze _self;
  final $Res Function(BridgeLayerEdit_Freeze) _then;

  /// Create a copy of BridgeLayerEdit
  /// with the given fields replaced by the non-null parameter values.
  @pragma('vm:prefer-inline')
  $Res call({
    Object? frame = null,
    Object? holdFrames = null,
  }) {
    return _then(BridgeLayerEdit_Freeze(
      frame: null == frame
          ? _self.frame
          : frame // ignore: cast_nullable_to_non_nullable
              as int,
      holdFrames: null == holdFrames
          ? _self.holdFrames
          : holdFrames // ignore: cast_nullable_to_non_nullable
              as int,
    ));
  }
}

/// @nodoc

class BridgeLayerEdit_Interpolation extends BridgeLayerEdit {
  const BridgeLayerEdit_Interpolation({required this.value}) : super._();

  final BridgeRetimeInterp value;

  /// Create a copy of BridgeLayerEdit
  /// with the given fields replaced by the non-null parameter values.
  @JsonKey(includeFromJson: false, includeToJson: false)
  @pragma('vm:prefer-inline')
  $BridgeLayerEdit_InterpolationCopyWith<BridgeLayerEdit_Interpolation>
      get copyWith => _$BridgeLayerEdit_InterpolationCopyWithImpl<
          BridgeLayerEdit_Interpolation>(this, _$identity);

  @override
  bool operator ==(Object other) {
    return identical(this, other) ||
        (other.runtimeType == runtimeType &&
            other is BridgeLayerEdit_Interpolation &&
            (identical(other.value, value) || other.value == value));
  }

  @override
  int get hashCode => Object.hash(runtimeType, value);

  @override
  String toString() {
    return 'BridgeLayerEdit.interpolation(value: $value)';
  }
}

/// @nodoc
abstract mixin class $BridgeLayerEdit_InterpolationCopyWith<$Res>
    implements $BridgeLayerEditCopyWith<$Res> {
  factory $BridgeLayerEdit_InterpolationCopyWith(
          BridgeLayerEdit_Interpolation value,
          $Res Function(BridgeLayerEdit_Interpolation) _then) =
      _$BridgeLayerEdit_InterpolationCopyWithImpl;
  @useResult
  $Res call({BridgeRetimeInterp value});
}

/// @nodoc
class _$BridgeLayerEdit_InterpolationCopyWithImpl<$Res>
    implements $BridgeLayerEdit_InterpolationCopyWith<$Res> {
  _$BridgeLayerEdit_InterpolationCopyWithImpl(this._self, this._then);

  final BridgeLayerEdit_Interpolation _self;
  final $Res Function(BridgeLayerEdit_Interpolation) _then;

  /// Create a copy of BridgeLayerEdit
  /// with the given fields replaced by the non-null parameter values.
  @pragma('vm:prefer-inline')
  $Res call({
    Object? value = null,
  }) {
    return _then(BridgeLayerEdit_Interpolation(
      value: null == value
          ? _self.value
          : value // ignore: cast_nullable_to_non_nullable
              as BridgeRetimeInterp,
    ));
  }
}

// dart format on
