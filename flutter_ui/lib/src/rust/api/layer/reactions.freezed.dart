// GENERATED CODE - DO NOT MODIFY BY HAND
// coverage:ignore-file
// ignore_for_file: type=lint
// ignore_for_file: unused_element, deprecated_member_use, deprecated_member_use_from_same_package, use_function_type_syntax_for_parameters, unnecessary_const, avoid_init_to_null, invalid_override_different_default_values_named, prefer_expression_function_bodies, annotate_overrides, invalid_annotation_target, unnecessary_question_mark

part of 'reactions.dart';

// **************************************************************************
// FreezedGenerator
// **************************************************************************

// dart format off
T _$identity<T>(T value) => value;

/// @nodoc
mixin _$BridgeHearing {
  @override
  bool operator ==(Object other) {
    return identical(this, other) ||
        (other.runtimeType == runtimeType && other is BridgeHearing);
  }

  @override
  int get hashCode => runtimeType.hashCode;

  @override
  String toString() {
    return 'BridgeHearing()';
  }
}

/// @nodoc
class $BridgeHearingCopyWith<$Res> {
  $BridgeHearingCopyWith(BridgeHearing _, $Res Function(BridgeHearing) __);
}

/// Adds pattern-matching-related methods to [BridgeHearing].
extension BridgeHearingPatterns on BridgeHearing {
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
    TResult Function(BridgeHearing_Comp value)? comp,
    TResult Function(BridgeHearing_Layer value)? layer,
    TResult Function(BridgeHearing_Band value)? band,
    required TResult orElse(),
  }) {
    final _that = this;
    switch (_that) {
      case BridgeHearing_Comp() when comp != null:
        return comp(_that);
      case BridgeHearing_Layer() when layer != null:
        return layer(_that);
      case BridgeHearing_Band() when band != null:
        return band(_that);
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
    required TResult Function(BridgeHearing_Comp value) comp,
    required TResult Function(BridgeHearing_Layer value) layer,
    required TResult Function(BridgeHearing_Band value) band,
  }) {
    final _that = this;
    switch (_that) {
      case BridgeHearing_Comp():
        return comp(_that);
      case BridgeHearing_Layer():
        return layer(_that);
      case BridgeHearing_Band():
        return band(_that);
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
    TResult? Function(BridgeHearing_Comp value)? comp,
    TResult? Function(BridgeHearing_Layer value)? layer,
    TResult? Function(BridgeHearing_Band value)? band,
  }) {
    final _that = this;
    switch (_that) {
      case BridgeHearing_Comp() when comp != null:
        return comp(_that);
      case BridgeHearing_Layer() when layer != null:
        return layer(_that);
      case BridgeHearing_Band() when band != null:
        return band(_that);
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
    TResult Function()? comp,
    TResult Function(UuidValue field0)? layer,
    TResult Function(UuidValue field0)? band,
    required TResult orElse(),
  }) {
    final _that = this;
    switch (_that) {
      case BridgeHearing_Comp() when comp != null:
        return comp();
      case BridgeHearing_Layer() when layer != null:
        return layer(_that.field0);
      case BridgeHearing_Band() when band != null:
        return band(_that.field0);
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
    required TResult Function() comp,
    required TResult Function(UuidValue field0) layer,
    required TResult Function(UuidValue field0) band,
  }) {
    final _that = this;
    switch (_that) {
      case BridgeHearing_Comp():
        return comp();
      case BridgeHearing_Layer():
        return layer(_that.field0);
      case BridgeHearing_Band():
        return band(_that.field0);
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
    TResult? Function()? comp,
    TResult? Function(UuidValue field0)? layer,
    TResult? Function(UuidValue field0)? band,
  }) {
    final _that = this;
    switch (_that) {
      case BridgeHearing_Comp() when comp != null:
        return comp();
      case BridgeHearing_Layer() when layer != null:
        return layer(_that.field0);
      case BridgeHearing_Band() when band != null:
        return band(_that.field0);
      case _:
        return null;
    }
  }
}

/// @nodoc

class BridgeHearing_Comp extends BridgeHearing {
  const BridgeHearing_Comp() : super._();

  @override
  bool operator ==(Object other) {
    return identical(this, other) ||
        (other.runtimeType == runtimeType && other is BridgeHearing_Comp);
  }

  @override
  int get hashCode => runtimeType.hashCode;

  @override
  String toString() {
    return 'BridgeHearing.comp()';
  }
}

/// @nodoc

class BridgeHearing_Layer extends BridgeHearing {
  const BridgeHearing_Layer(this.field0) : super._();

  final UuidValue field0;

  /// Create a copy of BridgeHearing
  /// with the given fields replaced by the non-null parameter values.
  @JsonKey(includeFromJson: false, includeToJson: false)
  @pragma('vm:prefer-inline')
  $BridgeHearing_LayerCopyWith<BridgeHearing_Layer> get copyWith =>
      _$BridgeHearing_LayerCopyWithImpl<BridgeHearing_Layer>(this, _$identity);

  @override
  bool operator ==(Object other) {
    return identical(this, other) ||
        (other.runtimeType == runtimeType &&
            other is BridgeHearing_Layer &&
            (identical(other.field0, field0) || other.field0 == field0));
  }

  @override
  int get hashCode => Object.hash(runtimeType, field0);

  @override
  String toString() {
    return 'BridgeHearing.layer(field0: $field0)';
  }
}

/// @nodoc
abstract mixin class $BridgeHearing_LayerCopyWith<$Res>
    implements $BridgeHearingCopyWith<$Res> {
  factory $BridgeHearing_LayerCopyWith(
          BridgeHearing_Layer value, $Res Function(BridgeHearing_Layer) _then) =
      _$BridgeHearing_LayerCopyWithImpl;
  @useResult
  $Res call({UuidValue field0});
}

/// @nodoc
class _$BridgeHearing_LayerCopyWithImpl<$Res>
    implements $BridgeHearing_LayerCopyWith<$Res> {
  _$BridgeHearing_LayerCopyWithImpl(this._self, this._then);

  final BridgeHearing_Layer _self;
  final $Res Function(BridgeHearing_Layer) _then;

  /// Create a copy of BridgeHearing
  /// with the given fields replaced by the non-null parameter values.
  @pragma('vm:prefer-inline')
  $Res call({
    Object? field0 = null,
  }) {
    return _then(BridgeHearing_Layer(
      null == field0
          ? _self.field0
          : field0 // ignore: cast_nullable_to_non_nullable
              as UuidValue,
    ));
  }
}

/// @nodoc

class BridgeHearing_Band extends BridgeHearing {
  const BridgeHearing_Band(this.field0) : super._();

  final UuidValue field0;

  /// Create a copy of BridgeHearing
  /// with the given fields replaced by the non-null parameter values.
  @JsonKey(includeFromJson: false, includeToJson: false)
  @pragma('vm:prefer-inline')
  $BridgeHearing_BandCopyWith<BridgeHearing_Band> get copyWith =>
      _$BridgeHearing_BandCopyWithImpl<BridgeHearing_Band>(this, _$identity);

  @override
  bool operator ==(Object other) {
    return identical(this, other) ||
        (other.runtimeType == runtimeType &&
            other is BridgeHearing_Band &&
            (identical(other.field0, field0) || other.field0 == field0));
  }

  @override
  int get hashCode => Object.hash(runtimeType, field0);

  @override
  String toString() {
    return 'BridgeHearing.band(field0: $field0)';
  }
}

/// @nodoc
abstract mixin class $BridgeHearing_BandCopyWith<$Res>
    implements $BridgeHearingCopyWith<$Res> {
  factory $BridgeHearing_BandCopyWith(
          BridgeHearing_Band value, $Res Function(BridgeHearing_Band) _then) =
      _$BridgeHearing_BandCopyWithImpl;
  @useResult
  $Res call({UuidValue field0});
}

/// @nodoc
class _$BridgeHearing_BandCopyWithImpl<$Res>
    implements $BridgeHearing_BandCopyWith<$Res> {
  _$BridgeHearing_BandCopyWithImpl(this._self, this._then);

  final BridgeHearing_Band _self;
  final $Res Function(BridgeHearing_Band) _then;

  /// Create a copy of BridgeHearing
  /// with the given fields replaced by the non-null parameter values.
  @pragma('vm:prefer-inline')
  $Res call({
    Object? field0 = null,
  }) {
    return _then(BridgeHearing_Band(
      null == field0
          ? _self.field0
          : field0 // ignore: cast_nullable_to_non_nullable
              as UuidValue,
    ));
  }
}

// dart format on
