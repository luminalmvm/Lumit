// GENERATED CODE - DO NOT MODIFY BY HAND
// coverage:ignore-file
// ignore_for_file: type=lint
// ignore_for_file: unused_element, deprecated_member_use, deprecated_member_use_from_same_package, use_function_type_syntax_for_parameters, unnecessary_const, avoid_init_to_null, invalid_override_different_default_values_named, prefer_expression_function_bodies, annotate_overrides, invalid_annotation_target, unnecessary_question_mark

part of 'selection.dart';

// **************************************************************************
// FreezedGenerator
// **************************************************************************

// dart format off
T _$identity<T>(T value) => value;

/// @nodoc
mixin _$BridgeSelectionEdit {
  @override
  bool operator ==(Object other) {
    return identical(this, other) ||
        (other.runtimeType == runtimeType && other is BridgeSelectionEdit);
  }

  @override
  int get hashCode => runtimeType.hashCode;

  @override
  String toString() {
    return 'BridgeSelectionEdit()';
  }
}

/// @nodoc
class $BridgeSelectionEditCopyWith<$Res> {
  $BridgeSelectionEditCopyWith(
      BridgeSelectionEdit _, $Res Function(BridgeSelectionEdit) __);
}

/// Adds pattern-matching-related methods to [BridgeSelectionEdit].
extension BridgeSelectionEditPatterns on BridgeSelectionEdit {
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
    TResult Function(BridgeSelectionEdit_Replace value)? replace,
    TResult Function(BridgeSelectionEdit_MakeIndependent value)?
        makeIndependent,
    TResult Function(BridgeSelectionEdit_Group value)? group,
    TResult Function(BridgeSelectionEdit_Blend value)? blend,
    TResult Function(BridgeSelectionEdit_Speed value)? speed,
    TResult Function(BridgeSelectionEdit_Curves value)? curves,
    TResult Function(BridgeSelectionEdit_Stretch value)? stretch,
    required TResult orElse(),
  }) {
    final _that = this;
    switch (_that) {
      case BridgeSelectionEdit_Replace() when replace != null:
        return replace(_that);
      case BridgeSelectionEdit_MakeIndependent() when makeIndependent != null:
        return makeIndependent(_that);
      case BridgeSelectionEdit_Group() when group != null:
        return group(_that);
      case BridgeSelectionEdit_Blend() when blend != null:
        return blend(_that);
      case BridgeSelectionEdit_Speed() when speed != null:
        return speed(_that);
      case BridgeSelectionEdit_Curves() when curves != null:
        return curves(_that);
      case BridgeSelectionEdit_Stretch() when stretch != null:
        return stretch(_that);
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
    required TResult Function(BridgeSelectionEdit_Replace value) replace,
    required TResult Function(BridgeSelectionEdit_MakeIndependent value)
        makeIndependent,
    required TResult Function(BridgeSelectionEdit_Group value) group,
    required TResult Function(BridgeSelectionEdit_Blend value) blend,
    required TResult Function(BridgeSelectionEdit_Speed value) speed,
    required TResult Function(BridgeSelectionEdit_Curves value) curves,
    required TResult Function(BridgeSelectionEdit_Stretch value) stretch,
  }) {
    final _that = this;
    switch (_that) {
      case BridgeSelectionEdit_Replace():
        return replace(_that);
      case BridgeSelectionEdit_MakeIndependent():
        return makeIndependent(_that);
      case BridgeSelectionEdit_Group():
        return group(_that);
      case BridgeSelectionEdit_Blend():
        return blend(_that);
      case BridgeSelectionEdit_Speed():
        return speed(_that);
      case BridgeSelectionEdit_Curves():
        return curves(_that);
      case BridgeSelectionEdit_Stretch():
        return stretch(_that);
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
    TResult? Function(BridgeSelectionEdit_Replace value)? replace,
    TResult? Function(BridgeSelectionEdit_MakeIndependent value)?
        makeIndependent,
    TResult? Function(BridgeSelectionEdit_Group value)? group,
    TResult? Function(BridgeSelectionEdit_Blend value)? blend,
    TResult? Function(BridgeSelectionEdit_Speed value)? speed,
    TResult? Function(BridgeSelectionEdit_Curves value)? curves,
    TResult? Function(BridgeSelectionEdit_Stretch value)? stretch,
  }) {
    final _that = this;
    switch (_that) {
      case BridgeSelectionEdit_Replace() when replace != null:
        return replace(_that);
      case BridgeSelectionEdit_MakeIndependent() when makeIndependent != null:
        return makeIndependent(_that);
      case BridgeSelectionEdit_Group() when group != null:
        return group(_that);
      case BridgeSelectionEdit_Blend() when blend != null:
        return blend(_that);
      case BridgeSelectionEdit_Speed() when speed != null:
        return speed(_that);
      case BridgeSelectionEdit_Curves() when curves != null:
        return curves(_that);
      case BridgeSelectionEdit_Stretch() when stretch != null:
        return stretch(_that);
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
    TResult Function(UuidValue clip, UuidValue footage, BridgeRational sourceIn,
            bool linked)?
        replace,
    TResult Function(UuidValue clip)? makeIndependent,
    TResult Function(List<UuidValue> clips, bool join)? group,
    TResult Function(List<UuidValue> clips, int? index)? blend,
    TResult Function(List<UuidValue> clips, double percent, bool keepDirection,
            bool linked)?
        speed,
    TResult Function(List<BridgeClipCurve> curves, bool linked)? curves,
    TResult Function(List<UuidValue> clips, int frames, bool fromStart,
            bool ripple, bool linked)?
        stretch,
    required TResult orElse(),
  }) {
    final _that = this;
    switch (_that) {
      case BridgeSelectionEdit_Replace() when replace != null:
        return replace(_that.clip, _that.footage, _that.sourceIn, _that.linked);
      case BridgeSelectionEdit_MakeIndependent() when makeIndependent != null:
        return makeIndependent(_that.clip);
      case BridgeSelectionEdit_Group() when group != null:
        return group(_that.clips, _that.join);
      case BridgeSelectionEdit_Blend() when blend != null:
        return blend(_that.clips, _that.index);
      case BridgeSelectionEdit_Speed() when speed != null:
        return speed(
            _that.clips, _that.percent, _that.keepDirection, _that.linked);
      case BridgeSelectionEdit_Curves() when curves != null:
        return curves(_that.curves, _that.linked);
      case BridgeSelectionEdit_Stretch() when stretch != null:
        return stretch(_that.clips, _that.frames, _that.fromStart, _that.ripple,
            _that.linked);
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
    required TResult Function(UuidValue clip, UuidValue footage,
            BridgeRational sourceIn, bool linked)
        replace,
    required TResult Function(UuidValue clip) makeIndependent,
    required TResult Function(List<UuidValue> clips, bool join) group,
    required TResult Function(List<UuidValue> clips, int? index) blend,
    required TResult Function(List<UuidValue> clips, double percent,
            bool keepDirection, bool linked)
        speed,
    required TResult Function(List<BridgeClipCurve> curves, bool linked) curves,
    required TResult Function(List<UuidValue> clips, int frames, bool fromStart,
            bool ripple, bool linked)
        stretch,
  }) {
    final _that = this;
    switch (_that) {
      case BridgeSelectionEdit_Replace():
        return replace(_that.clip, _that.footage, _that.sourceIn, _that.linked);
      case BridgeSelectionEdit_MakeIndependent():
        return makeIndependent(_that.clip);
      case BridgeSelectionEdit_Group():
        return group(_that.clips, _that.join);
      case BridgeSelectionEdit_Blend():
        return blend(_that.clips, _that.index);
      case BridgeSelectionEdit_Speed():
        return speed(
            _that.clips, _that.percent, _that.keepDirection, _that.linked);
      case BridgeSelectionEdit_Curves():
        return curves(_that.curves, _that.linked);
      case BridgeSelectionEdit_Stretch():
        return stretch(_that.clips, _that.frames, _that.fromStart, _that.ripple,
            _that.linked);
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
    TResult? Function(UuidValue clip, UuidValue footage,
            BridgeRational sourceIn, bool linked)?
        replace,
    TResult? Function(UuidValue clip)? makeIndependent,
    TResult? Function(List<UuidValue> clips, bool join)? group,
    TResult? Function(List<UuidValue> clips, int? index)? blend,
    TResult? Function(List<UuidValue> clips, double percent, bool keepDirection,
            bool linked)?
        speed,
    TResult? Function(List<BridgeClipCurve> curves, bool linked)? curves,
    TResult? Function(List<UuidValue> clips, int frames, bool fromStart,
            bool ripple, bool linked)?
        stretch,
  }) {
    final _that = this;
    switch (_that) {
      case BridgeSelectionEdit_Replace() when replace != null:
        return replace(_that.clip, _that.footage, _that.sourceIn, _that.linked);
      case BridgeSelectionEdit_MakeIndependent() when makeIndependent != null:
        return makeIndependent(_that.clip);
      case BridgeSelectionEdit_Group() when group != null:
        return group(_that.clips, _that.join);
      case BridgeSelectionEdit_Blend() when blend != null:
        return blend(_that.clips, _that.index);
      case BridgeSelectionEdit_Speed() when speed != null:
        return speed(
            _that.clips, _that.percent, _that.keepDirection, _that.linked);
      case BridgeSelectionEdit_Curves() when curves != null:
        return curves(_that.curves, _that.linked);
      case BridgeSelectionEdit_Stretch() when stretch != null:
        return stretch(_that.clips, _that.frames, _that.fromStart, _that.ripple,
            _that.linked);
      case _:
        return null;
    }
  }
}

/// @nodoc

class BridgeSelectionEdit_Replace extends BridgeSelectionEdit {
  const BridgeSelectionEdit_Replace(
      {required this.clip,
      required this.footage,
      required this.sourceIn,
      required this.linked})
      : super._();

  final UuidValue clip;
  final UuidValue footage;
  final BridgeRational sourceIn;
  final bool linked;

  /// Create a copy of BridgeSelectionEdit
  /// with the given fields replaced by the non-null parameter values.
  @JsonKey(includeFromJson: false, includeToJson: false)
  @pragma('vm:prefer-inline')
  $BridgeSelectionEdit_ReplaceCopyWith<BridgeSelectionEdit_Replace>
      get copyWith => _$BridgeSelectionEdit_ReplaceCopyWithImpl<
          BridgeSelectionEdit_Replace>(this, _$identity);

  @override
  bool operator ==(Object other) {
    return identical(this, other) ||
        (other.runtimeType == runtimeType &&
            other is BridgeSelectionEdit_Replace &&
            (identical(other.clip, clip) || other.clip == clip) &&
            (identical(other.footage, footage) || other.footage == footage) &&
            (identical(other.sourceIn, sourceIn) ||
                other.sourceIn == sourceIn) &&
            (identical(other.linked, linked) || other.linked == linked));
  }

  @override
  int get hashCode => Object.hash(runtimeType, clip, footage, sourceIn, linked);

  @override
  String toString() {
    return 'BridgeSelectionEdit.replace(clip: $clip, footage: $footage, sourceIn: $sourceIn, linked: $linked)';
  }
}

/// @nodoc
abstract mixin class $BridgeSelectionEdit_ReplaceCopyWith<$Res>
    implements $BridgeSelectionEditCopyWith<$Res> {
  factory $BridgeSelectionEdit_ReplaceCopyWith(
          BridgeSelectionEdit_Replace value,
          $Res Function(BridgeSelectionEdit_Replace) _then) =
      _$BridgeSelectionEdit_ReplaceCopyWithImpl;
  @useResult
  $Res call(
      {UuidValue clip,
      UuidValue footage,
      BridgeRational sourceIn,
      bool linked});
}

/// @nodoc
class _$BridgeSelectionEdit_ReplaceCopyWithImpl<$Res>
    implements $BridgeSelectionEdit_ReplaceCopyWith<$Res> {
  _$BridgeSelectionEdit_ReplaceCopyWithImpl(this._self, this._then);

  final BridgeSelectionEdit_Replace _self;
  final $Res Function(BridgeSelectionEdit_Replace) _then;

  /// Create a copy of BridgeSelectionEdit
  /// with the given fields replaced by the non-null parameter values.
  @pragma('vm:prefer-inline')
  $Res call({
    Object? clip = null,
    Object? footage = null,
    Object? sourceIn = null,
    Object? linked = null,
  }) {
    return _then(BridgeSelectionEdit_Replace(
      clip: null == clip
          ? _self.clip
          : clip // ignore: cast_nullable_to_non_nullable
              as UuidValue,
      footage: null == footage
          ? _self.footage
          : footage // ignore: cast_nullable_to_non_nullable
              as UuidValue,
      sourceIn: null == sourceIn
          ? _self.sourceIn
          : sourceIn // ignore: cast_nullable_to_non_nullable
              as BridgeRational,
      linked: null == linked
          ? _self.linked
          : linked // ignore: cast_nullable_to_non_nullable
              as bool,
    ));
  }
}

/// @nodoc

class BridgeSelectionEdit_MakeIndependent extends BridgeSelectionEdit {
  const BridgeSelectionEdit_MakeIndependent({required this.clip}) : super._();

  final UuidValue clip;

  /// Create a copy of BridgeSelectionEdit
  /// with the given fields replaced by the non-null parameter values.
  @JsonKey(includeFromJson: false, includeToJson: false)
  @pragma('vm:prefer-inline')
  $BridgeSelectionEdit_MakeIndependentCopyWith<
          BridgeSelectionEdit_MakeIndependent>
      get copyWith => _$BridgeSelectionEdit_MakeIndependentCopyWithImpl<
          BridgeSelectionEdit_MakeIndependent>(this, _$identity);

  @override
  bool operator ==(Object other) {
    return identical(this, other) ||
        (other.runtimeType == runtimeType &&
            other is BridgeSelectionEdit_MakeIndependent &&
            (identical(other.clip, clip) || other.clip == clip));
  }

  @override
  int get hashCode => Object.hash(runtimeType, clip);

  @override
  String toString() {
    return 'BridgeSelectionEdit.makeIndependent(clip: $clip)';
  }
}

/// @nodoc
abstract mixin class $BridgeSelectionEdit_MakeIndependentCopyWith<$Res>
    implements $BridgeSelectionEditCopyWith<$Res> {
  factory $BridgeSelectionEdit_MakeIndependentCopyWith(
          BridgeSelectionEdit_MakeIndependent value,
          $Res Function(BridgeSelectionEdit_MakeIndependent) _then) =
      _$BridgeSelectionEdit_MakeIndependentCopyWithImpl;
  @useResult
  $Res call({UuidValue clip});
}

/// @nodoc
class _$BridgeSelectionEdit_MakeIndependentCopyWithImpl<$Res>
    implements $BridgeSelectionEdit_MakeIndependentCopyWith<$Res> {
  _$BridgeSelectionEdit_MakeIndependentCopyWithImpl(this._self, this._then);

  final BridgeSelectionEdit_MakeIndependent _self;
  final $Res Function(BridgeSelectionEdit_MakeIndependent) _then;

  /// Create a copy of BridgeSelectionEdit
  /// with the given fields replaced by the non-null parameter values.
  @pragma('vm:prefer-inline')
  $Res call({
    Object? clip = null,
  }) {
    return _then(BridgeSelectionEdit_MakeIndependent(
      clip: null == clip
          ? _self.clip
          : clip // ignore: cast_nullable_to_non_nullable
              as UuidValue,
    ));
  }
}

/// @nodoc

class BridgeSelectionEdit_Group extends BridgeSelectionEdit {
  const BridgeSelectionEdit_Group(
      {required final List<UuidValue> clips, required this.join})
      : _clips = clips,
        super._();

  final List<UuidValue> _clips;
  List<UuidValue> get clips {
    if (_clips is EqualUnmodifiableListView) return _clips;
    // ignore: implicit_dynamic_type
    return EqualUnmodifiableListView(_clips);
  }

  final bool join;

  /// Create a copy of BridgeSelectionEdit
  /// with the given fields replaced by the non-null parameter values.
  @JsonKey(includeFromJson: false, includeToJson: false)
  @pragma('vm:prefer-inline')
  $BridgeSelectionEdit_GroupCopyWith<BridgeSelectionEdit_Group> get copyWith =>
      _$BridgeSelectionEdit_GroupCopyWithImpl<BridgeSelectionEdit_Group>(
          this, _$identity);

  @override
  bool operator ==(Object other) {
    return identical(this, other) ||
        (other.runtimeType == runtimeType &&
            other is BridgeSelectionEdit_Group &&
            const DeepCollectionEquality().equals(other._clips, _clips) &&
            (identical(other.join, join) || other.join == join));
  }

  @override
  int get hashCode => Object.hash(
      runtimeType, const DeepCollectionEquality().hash(_clips), join);

  @override
  String toString() {
    return 'BridgeSelectionEdit.group(clips: $clips, join: $join)';
  }
}

/// @nodoc
abstract mixin class $BridgeSelectionEdit_GroupCopyWith<$Res>
    implements $BridgeSelectionEditCopyWith<$Res> {
  factory $BridgeSelectionEdit_GroupCopyWith(BridgeSelectionEdit_Group value,
          $Res Function(BridgeSelectionEdit_Group) _then) =
      _$BridgeSelectionEdit_GroupCopyWithImpl;
  @useResult
  $Res call({List<UuidValue> clips, bool join});
}

/// @nodoc
class _$BridgeSelectionEdit_GroupCopyWithImpl<$Res>
    implements $BridgeSelectionEdit_GroupCopyWith<$Res> {
  _$BridgeSelectionEdit_GroupCopyWithImpl(this._self, this._then);

  final BridgeSelectionEdit_Group _self;
  final $Res Function(BridgeSelectionEdit_Group) _then;

  /// Create a copy of BridgeSelectionEdit
  /// with the given fields replaced by the non-null parameter values.
  @pragma('vm:prefer-inline')
  $Res call({
    Object? clips = null,
    Object? join = null,
  }) {
    return _then(BridgeSelectionEdit_Group(
      clips: null == clips
          ? _self._clips
          : clips // ignore: cast_nullable_to_non_nullable
              as List<UuidValue>,
      join: null == join
          ? _self.join
          : join // ignore: cast_nullable_to_non_nullable
              as bool,
    ));
  }
}

/// @nodoc

class BridgeSelectionEdit_Blend extends BridgeSelectionEdit {
  const BridgeSelectionEdit_Blend(
      {required final List<UuidValue> clips, this.index})
      : _clips = clips,
        super._();

  final List<UuidValue> _clips;
  List<UuidValue> get clips {
    if (_clips is EqualUnmodifiableListView) return _clips;
    // ignore: implicit_dynamic_type
    return EqualUnmodifiableListView(_clips);
  }

  final int? index;

  /// Create a copy of BridgeSelectionEdit
  /// with the given fields replaced by the non-null parameter values.
  @JsonKey(includeFromJson: false, includeToJson: false)
  @pragma('vm:prefer-inline')
  $BridgeSelectionEdit_BlendCopyWith<BridgeSelectionEdit_Blend> get copyWith =>
      _$BridgeSelectionEdit_BlendCopyWithImpl<BridgeSelectionEdit_Blend>(
          this, _$identity);

  @override
  bool operator ==(Object other) {
    return identical(this, other) ||
        (other.runtimeType == runtimeType &&
            other is BridgeSelectionEdit_Blend &&
            const DeepCollectionEquality().equals(other._clips, _clips) &&
            (identical(other.index, index) || other.index == index));
  }

  @override
  int get hashCode => Object.hash(
      runtimeType, const DeepCollectionEquality().hash(_clips), index);

  @override
  String toString() {
    return 'BridgeSelectionEdit.blend(clips: $clips, index: $index)';
  }
}

/// @nodoc
abstract mixin class $BridgeSelectionEdit_BlendCopyWith<$Res>
    implements $BridgeSelectionEditCopyWith<$Res> {
  factory $BridgeSelectionEdit_BlendCopyWith(BridgeSelectionEdit_Blend value,
          $Res Function(BridgeSelectionEdit_Blend) _then) =
      _$BridgeSelectionEdit_BlendCopyWithImpl;
  @useResult
  $Res call({List<UuidValue> clips, int? index});
}

/// @nodoc
class _$BridgeSelectionEdit_BlendCopyWithImpl<$Res>
    implements $BridgeSelectionEdit_BlendCopyWith<$Res> {
  _$BridgeSelectionEdit_BlendCopyWithImpl(this._self, this._then);

  final BridgeSelectionEdit_Blend _self;
  final $Res Function(BridgeSelectionEdit_Blend) _then;

  /// Create a copy of BridgeSelectionEdit
  /// with the given fields replaced by the non-null parameter values.
  @pragma('vm:prefer-inline')
  $Res call({
    Object? clips = null,
    Object? index = freezed,
  }) {
    return _then(BridgeSelectionEdit_Blend(
      clips: null == clips
          ? _self._clips
          : clips // ignore: cast_nullable_to_non_nullable
              as List<UuidValue>,
      index: freezed == index
          ? _self.index
          : index // ignore: cast_nullable_to_non_nullable
              as int?,
    ));
  }
}

/// @nodoc

class BridgeSelectionEdit_Speed extends BridgeSelectionEdit {
  const BridgeSelectionEdit_Speed(
      {required final List<UuidValue> clips,
      required this.percent,
      required this.keepDirection,
      required this.linked})
      : _clips = clips,
        super._();

  final List<UuidValue> _clips;
  List<UuidValue> get clips {
    if (_clips is EqualUnmodifiableListView) return _clips;
    // ignore: implicit_dynamic_type
    return EqualUnmodifiableListView(_clips);
  }

  final double percent;
  final bool keepDirection;
  final bool linked;

  /// Create a copy of BridgeSelectionEdit
  /// with the given fields replaced by the non-null parameter values.
  @JsonKey(includeFromJson: false, includeToJson: false)
  @pragma('vm:prefer-inline')
  $BridgeSelectionEdit_SpeedCopyWith<BridgeSelectionEdit_Speed> get copyWith =>
      _$BridgeSelectionEdit_SpeedCopyWithImpl<BridgeSelectionEdit_Speed>(
          this, _$identity);

  @override
  bool operator ==(Object other) {
    return identical(this, other) ||
        (other.runtimeType == runtimeType &&
            other is BridgeSelectionEdit_Speed &&
            const DeepCollectionEquality().equals(other._clips, _clips) &&
            (identical(other.percent, percent) || other.percent == percent) &&
            (identical(other.keepDirection, keepDirection) ||
                other.keepDirection == keepDirection) &&
            (identical(other.linked, linked) || other.linked == linked));
  }

  @override
  int get hashCode => Object.hash(
      runtimeType,
      const DeepCollectionEquality().hash(_clips),
      percent,
      keepDirection,
      linked);

  @override
  String toString() {
    return 'BridgeSelectionEdit.speed(clips: $clips, percent: $percent, keepDirection: $keepDirection, linked: $linked)';
  }
}

/// @nodoc
abstract mixin class $BridgeSelectionEdit_SpeedCopyWith<$Res>
    implements $BridgeSelectionEditCopyWith<$Res> {
  factory $BridgeSelectionEdit_SpeedCopyWith(BridgeSelectionEdit_Speed value,
          $Res Function(BridgeSelectionEdit_Speed) _then) =
      _$BridgeSelectionEdit_SpeedCopyWithImpl;
  @useResult
  $Res call(
      {List<UuidValue> clips, double percent, bool keepDirection, bool linked});
}

/// @nodoc
class _$BridgeSelectionEdit_SpeedCopyWithImpl<$Res>
    implements $BridgeSelectionEdit_SpeedCopyWith<$Res> {
  _$BridgeSelectionEdit_SpeedCopyWithImpl(this._self, this._then);

  final BridgeSelectionEdit_Speed _self;
  final $Res Function(BridgeSelectionEdit_Speed) _then;

  /// Create a copy of BridgeSelectionEdit
  /// with the given fields replaced by the non-null parameter values.
  @pragma('vm:prefer-inline')
  $Res call({
    Object? clips = null,
    Object? percent = null,
    Object? keepDirection = null,
    Object? linked = null,
  }) {
    return _then(BridgeSelectionEdit_Speed(
      clips: null == clips
          ? _self._clips
          : clips // ignore: cast_nullable_to_non_nullable
              as List<UuidValue>,
      percent: null == percent
          ? _self.percent
          : percent // ignore: cast_nullable_to_non_nullable
              as double,
      keepDirection: null == keepDirection
          ? _self.keepDirection
          : keepDirection // ignore: cast_nullable_to_non_nullable
              as bool,
      linked: null == linked
          ? _self.linked
          : linked // ignore: cast_nullable_to_non_nullable
              as bool,
    ));
  }
}

/// @nodoc

class BridgeSelectionEdit_Curves extends BridgeSelectionEdit {
  const BridgeSelectionEdit_Curves(
      {required final List<BridgeClipCurve> curves, required this.linked})
      : _curves = curves,
        super._();

  final List<BridgeClipCurve> _curves;
  List<BridgeClipCurve> get curves {
    if (_curves is EqualUnmodifiableListView) return _curves;
    // ignore: implicit_dynamic_type
    return EqualUnmodifiableListView(_curves);
  }

  final bool linked;

  /// Create a copy of BridgeSelectionEdit
  /// with the given fields replaced by the non-null parameter values.
  @JsonKey(includeFromJson: false, includeToJson: false)
  @pragma('vm:prefer-inline')
  $BridgeSelectionEdit_CurvesCopyWith<BridgeSelectionEdit_Curves>
      get copyWith =>
          _$BridgeSelectionEdit_CurvesCopyWithImpl<BridgeSelectionEdit_Curves>(
              this, _$identity);

  @override
  bool operator ==(Object other) {
    return identical(this, other) ||
        (other.runtimeType == runtimeType &&
            other is BridgeSelectionEdit_Curves &&
            const DeepCollectionEquality().equals(other._curves, _curves) &&
            (identical(other.linked, linked) || other.linked == linked));
  }

  @override
  int get hashCode => Object.hash(
      runtimeType, const DeepCollectionEquality().hash(_curves), linked);

  @override
  String toString() {
    return 'BridgeSelectionEdit.curves(curves: $curves, linked: $linked)';
  }
}

/// @nodoc
abstract mixin class $BridgeSelectionEdit_CurvesCopyWith<$Res>
    implements $BridgeSelectionEditCopyWith<$Res> {
  factory $BridgeSelectionEdit_CurvesCopyWith(BridgeSelectionEdit_Curves value,
          $Res Function(BridgeSelectionEdit_Curves) _then) =
      _$BridgeSelectionEdit_CurvesCopyWithImpl;
  @useResult
  $Res call({List<BridgeClipCurve> curves, bool linked});
}

/// @nodoc
class _$BridgeSelectionEdit_CurvesCopyWithImpl<$Res>
    implements $BridgeSelectionEdit_CurvesCopyWith<$Res> {
  _$BridgeSelectionEdit_CurvesCopyWithImpl(this._self, this._then);

  final BridgeSelectionEdit_Curves _self;
  final $Res Function(BridgeSelectionEdit_Curves) _then;

  /// Create a copy of BridgeSelectionEdit
  /// with the given fields replaced by the non-null parameter values.
  @pragma('vm:prefer-inline')
  $Res call({
    Object? curves = null,
    Object? linked = null,
  }) {
    return _then(BridgeSelectionEdit_Curves(
      curves: null == curves
          ? _self._curves
          : curves // ignore: cast_nullable_to_non_nullable
              as List<BridgeClipCurve>,
      linked: null == linked
          ? _self.linked
          : linked // ignore: cast_nullable_to_non_nullable
              as bool,
    ));
  }
}

/// @nodoc

class BridgeSelectionEdit_Stretch extends BridgeSelectionEdit {
  const BridgeSelectionEdit_Stretch(
      {required final List<UuidValue> clips,
      required this.frames,
      required this.fromStart,
      required this.ripple,
      required this.linked})
      : _clips = clips,
        super._();

  final List<UuidValue> _clips;
  List<UuidValue> get clips {
    if (_clips is EqualUnmodifiableListView) return _clips;
    // ignore: implicit_dynamic_type
    return EqualUnmodifiableListView(_clips);
  }

  final int frames;
  final bool fromStart;
  final bool ripple;
  final bool linked;

  /// Create a copy of BridgeSelectionEdit
  /// with the given fields replaced by the non-null parameter values.
  @JsonKey(includeFromJson: false, includeToJson: false)
  @pragma('vm:prefer-inline')
  $BridgeSelectionEdit_StretchCopyWith<BridgeSelectionEdit_Stretch>
      get copyWith => _$BridgeSelectionEdit_StretchCopyWithImpl<
          BridgeSelectionEdit_Stretch>(this, _$identity);

  @override
  bool operator ==(Object other) {
    return identical(this, other) ||
        (other.runtimeType == runtimeType &&
            other is BridgeSelectionEdit_Stretch &&
            const DeepCollectionEquality().equals(other._clips, _clips) &&
            (identical(other.frames, frames) || other.frames == frames) &&
            (identical(other.fromStart, fromStart) ||
                other.fromStart == fromStart) &&
            (identical(other.ripple, ripple) || other.ripple == ripple) &&
            (identical(other.linked, linked) || other.linked == linked));
  }

  @override
  int get hashCode => Object.hash(
      runtimeType,
      const DeepCollectionEquality().hash(_clips),
      frames,
      fromStart,
      ripple,
      linked);

  @override
  String toString() {
    return 'BridgeSelectionEdit.stretch(clips: $clips, frames: $frames, fromStart: $fromStart, ripple: $ripple, linked: $linked)';
  }
}

/// @nodoc
abstract mixin class $BridgeSelectionEdit_StretchCopyWith<$Res>
    implements $BridgeSelectionEditCopyWith<$Res> {
  factory $BridgeSelectionEdit_StretchCopyWith(
          BridgeSelectionEdit_Stretch value,
          $Res Function(BridgeSelectionEdit_Stretch) _then) =
      _$BridgeSelectionEdit_StretchCopyWithImpl;
  @useResult
  $Res call(
      {List<UuidValue> clips,
      int frames,
      bool fromStart,
      bool ripple,
      bool linked});
}

/// @nodoc
class _$BridgeSelectionEdit_StretchCopyWithImpl<$Res>
    implements $BridgeSelectionEdit_StretchCopyWith<$Res> {
  _$BridgeSelectionEdit_StretchCopyWithImpl(this._self, this._then);

  final BridgeSelectionEdit_Stretch _self;
  final $Res Function(BridgeSelectionEdit_Stretch) _then;

  /// Create a copy of BridgeSelectionEdit
  /// with the given fields replaced by the non-null parameter values.
  @pragma('vm:prefer-inline')
  $Res call({
    Object? clips = null,
    Object? frames = null,
    Object? fromStart = null,
    Object? ripple = null,
    Object? linked = null,
  }) {
    return _then(BridgeSelectionEdit_Stretch(
      clips: null == clips
          ? _self._clips
          : clips // ignore: cast_nullable_to_non_nullable
              as List<UuidValue>,
      frames: null == frames
          ? _self.frames
          : frames // ignore: cast_nullable_to_non_nullable
              as int,
      fromStart: null == fromStart
          ? _self.fromStart
          : fromStart // ignore: cast_nullable_to_non_nullable
              as bool,
      ripple: null == ripple
          ? _self.ripple
          : ripple // ignore: cast_nullable_to_non_nullable
              as bool,
      linked: null == linked
          ? _self.linked
          : linked // ignore: cast_nullable_to_non_nullable
              as bool,
    ));
  }
}

// dart format on
