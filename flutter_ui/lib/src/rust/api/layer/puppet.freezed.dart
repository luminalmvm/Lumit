// GENERATED CODE - DO NOT MODIFY BY HAND
// coverage:ignore-file
// ignore_for_file: type=lint
// ignore_for_file: unused_element, deprecated_member_use, deprecated_member_use_from_same_package, use_function_type_syntax_for_parameters, unnecessary_const, avoid_init_to_null, invalid_override_different_default_values_named, prefer_expression_function_bodies, annotate_overrides, invalid_annotation_target, unnecessary_question_mark

part of 'puppet.dart';

// **************************************************************************
// FreezedGenerator
// **************************************************************************

// dart format off
T _$identity<T>(T value) => value;

/// @nodoc
mixin _$BridgePuppetPinOutcome {
  @override
  bool operator ==(Object other) {
    return identical(this, other) ||
        (other.runtimeType == runtimeType && other is BridgePuppetPinOutcome);
  }

  @override
  int get hashCode => runtimeType.hashCode;

  @override
  String toString() {
    return 'BridgePuppetPinOutcome()';
  }
}

/// @nodoc
class $BridgePuppetPinOutcomeCopyWith<$Res> {
  $BridgePuppetPinOutcomeCopyWith(
      BridgePuppetPinOutcome _, $Res Function(BridgePuppetPinOutcome) __);
}

/// Adds pattern-matching-related methods to [BridgePuppetPinOutcome].
extension BridgePuppetPinOutcomePatterns on BridgePuppetPinOutcome {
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
    TResult Function(BridgePuppetPinOutcome_Placed value)? placed,
    TResult Function(BridgePuppetPinOutcome_NoMesh value)? noMesh,
    TResult Function(BridgePuppetPinOutcome_OutsideMesh value)? outsideMesh,
    required TResult orElse(),
  }) {
    final _that = this;
    switch (_that) {
      case BridgePuppetPinOutcome_Placed() when placed != null:
        return placed(_that);
      case BridgePuppetPinOutcome_NoMesh() when noMesh != null:
        return noMesh(_that);
      case BridgePuppetPinOutcome_OutsideMesh() when outsideMesh != null:
        return outsideMesh(_that);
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
    required TResult Function(BridgePuppetPinOutcome_Placed value) placed,
    required TResult Function(BridgePuppetPinOutcome_NoMesh value) noMesh,
    required TResult Function(BridgePuppetPinOutcome_OutsideMesh value)
        outsideMesh,
  }) {
    final _that = this;
    switch (_that) {
      case BridgePuppetPinOutcome_Placed():
        return placed(_that);
      case BridgePuppetPinOutcome_NoMesh():
        return noMesh(_that);
      case BridgePuppetPinOutcome_OutsideMesh():
        return outsideMesh(_that);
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
    TResult? Function(BridgePuppetPinOutcome_Placed value)? placed,
    TResult? Function(BridgePuppetPinOutcome_NoMesh value)? noMesh,
    TResult? Function(BridgePuppetPinOutcome_OutsideMesh value)? outsideMesh,
  }) {
    final _that = this;
    switch (_that) {
      case BridgePuppetPinOutcome_Placed() when placed != null:
        return placed(_that);
      case BridgePuppetPinOutcome_NoMesh() when noMesh != null:
        return noMesh(_that);
      case BridgePuppetPinOutcome_OutsideMesh() when outsideMesh != null:
        return outsideMesh(_that);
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
    TResult Function(UuidValue id)? placed,
    TResult Function()? noMesh,
    TResult Function()? outsideMesh,
    required TResult orElse(),
  }) {
    final _that = this;
    switch (_that) {
      case BridgePuppetPinOutcome_Placed() when placed != null:
        return placed(_that.id);
      case BridgePuppetPinOutcome_NoMesh() when noMesh != null:
        return noMesh();
      case BridgePuppetPinOutcome_OutsideMesh() when outsideMesh != null:
        return outsideMesh();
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
    required TResult Function(UuidValue id) placed,
    required TResult Function() noMesh,
    required TResult Function() outsideMesh,
  }) {
    final _that = this;
    switch (_that) {
      case BridgePuppetPinOutcome_Placed():
        return placed(_that.id);
      case BridgePuppetPinOutcome_NoMesh():
        return noMesh();
      case BridgePuppetPinOutcome_OutsideMesh():
        return outsideMesh();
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
    TResult? Function(UuidValue id)? placed,
    TResult? Function()? noMesh,
    TResult? Function()? outsideMesh,
  }) {
    final _that = this;
    switch (_that) {
      case BridgePuppetPinOutcome_Placed() when placed != null:
        return placed(_that.id);
      case BridgePuppetPinOutcome_NoMesh() when noMesh != null:
        return noMesh();
      case BridgePuppetPinOutcome_OutsideMesh() when outsideMesh != null:
        return outsideMesh();
      case _:
        return null;
    }
  }
}

/// @nodoc

class BridgePuppetPinOutcome_Placed extends BridgePuppetPinOutcome {
  const BridgePuppetPinOutcome_Placed({required this.id}) : super._();

  final UuidValue id;

  /// Create a copy of BridgePuppetPinOutcome
  /// with the given fields replaced by the non-null parameter values.
  @JsonKey(includeFromJson: false, includeToJson: false)
  @pragma('vm:prefer-inline')
  $BridgePuppetPinOutcome_PlacedCopyWith<BridgePuppetPinOutcome_Placed>
      get copyWith => _$BridgePuppetPinOutcome_PlacedCopyWithImpl<
          BridgePuppetPinOutcome_Placed>(this, _$identity);

  @override
  bool operator ==(Object other) {
    return identical(this, other) ||
        (other.runtimeType == runtimeType &&
            other is BridgePuppetPinOutcome_Placed &&
            (identical(other.id, id) || other.id == id));
  }

  @override
  int get hashCode => Object.hash(runtimeType, id);

  @override
  String toString() {
    return 'BridgePuppetPinOutcome.placed(id: $id)';
  }
}

/// @nodoc
abstract mixin class $BridgePuppetPinOutcome_PlacedCopyWith<$Res>
    implements $BridgePuppetPinOutcomeCopyWith<$Res> {
  factory $BridgePuppetPinOutcome_PlacedCopyWith(
          BridgePuppetPinOutcome_Placed value,
          $Res Function(BridgePuppetPinOutcome_Placed) _then) =
      _$BridgePuppetPinOutcome_PlacedCopyWithImpl;
  @useResult
  $Res call({UuidValue id});
}

/// @nodoc
class _$BridgePuppetPinOutcome_PlacedCopyWithImpl<$Res>
    implements $BridgePuppetPinOutcome_PlacedCopyWith<$Res> {
  _$BridgePuppetPinOutcome_PlacedCopyWithImpl(this._self, this._then);

  final BridgePuppetPinOutcome_Placed _self;
  final $Res Function(BridgePuppetPinOutcome_Placed) _then;

  /// Create a copy of BridgePuppetPinOutcome
  /// with the given fields replaced by the non-null parameter values.
  @pragma('vm:prefer-inline')
  $Res call({
    Object? id = null,
  }) {
    return _then(BridgePuppetPinOutcome_Placed(
      id: null == id
          ? _self.id
          : id // ignore: cast_nullable_to_non_nullable
              as UuidValue,
    ));
  }
}

/// @nodoc

class BridgePuppetPinOutcome_NoMesh extends BridgePuppetPinOutcome {
  const BridgePuppetPinOutcome_NoMesh() : super._();

  @override
  bool operator ==(Object other) {
    return identical(this, other) ||
        (other.runtimeType == runtimeType &&
            other is BridgePuppetPinOutcome_NoMesh);
  }

  @override
  int get hashCode => runtimeType.hashCode;

  @override
  String toString() {
    return 'BridgePuppetPinOutcome.noMesh()';
  }
}

/// @nodoc

class BridgePuppetPinOutcome_OutsideMesh extends BridgePuppetPinOutcome {
  const BridgePuppetPinOutcome_OutsideMesh() : super._();

  @override
  bool operator ==(Object other) {
    return identical(this, other) ||
        (other.runtimeType == runtimeType &&
            other is BridgePuppetPinOutcome_OutsideMesh);
  }

  @override
  int get hashCode => runtimeType.hashCode;

  @override
  String toString() {
    return 'BridgePuppetPinOutcome.outsideMesh()';
  }
}

// dart format on
