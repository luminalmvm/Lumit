// GENERATED CODE - DO NOT MODIFY BY HAND
// coverage:ignore-file
// ignore_for_file: type=lint
// ignore_for_file: unused_element, deprecated_member_use, deprecated_member_use_from_same_package, use_function_type_syntax_for_parameters, unnecessary_const, avoid_init_to_null, invalid_override_different_default_values_named, prefer_expression_function_bodies, annotate_overrides, invalid_annotation_target, unnecessary_question_mark

part of 'decompose.dart';

// **************************************************************************
// FreezedGenerator
// **************************************************************************

// dart format off
T _$identity<T>(T value) => value;

/// @nodoc
mixin _$BridgeUnpack {
  @override
  bool operator ==(Object other) {
    return identical(this, other) ||
        (other.runtimeType == runtimeType && other is BridgeUnpack);
  }

  @override
  int get hashCode => runtimeType.hashCode;

  @override
  String toString() {
    return 'BridgeUnpack()';
  }
}

/// @nodoc
class $BridgeUnpackCopyWith<$Res> {
  $BridgeUnpackCopyWith(BridgeUnpack _, $Res Function(BridgeUnpack) __);
}

/// Adds pattern-matching-related methods to [BridgeUnpack].
extension BridgeUnpackPatterns on BridgeUnpack {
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
    TResult Function(BridgeUnpack_Project value)? project,
    TResult Function(BridgeUnpack_Library value)? library_,
    TResult Function(BridgeUnpack_Clip value)? clip,
    TResult Function(BridgeUnpack_Layer value)? layer,
    required TResult orElse(),
  }) {
    final _that = this;
    switch (_that) {
      case BridgeUnpack_Project() when project != null:
        return project(_that);
      case BridgeUnpack_Library() when library_ != null:
        return library_(_that);
      case BridgeUnpack_Clip() when clip != null:
        return clip(_that);
      case BridgeUnpack_Layer() when layer != null:
        return layer(_that);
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
    required TResult Function(BridgeUnpack_Project value) project,
    required TResult Function(BridgeUnpack_Library value) library_,
    required TResult Function(BridgeUnpack_Clip value) clip,
    required TResult Function(BridgeUnpack_Layer value) layer,
  }) {
    final _that = this;
    switch (_that) {
      case BridgeUnpack_Project():
        return project(_that);
      case BridgeUnpack_Library():
        return library_(_that);
      case BridgeUnpack_Clip():
        return clip(_that);
      case BridgeUnpack_Layer():
        return layer(_that);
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
    TResult? Function(BridgeUnpack_Project value)? project,
    TResult? Function(BridgeUnpack_Library value)? library_,
    TResult? Function(BridgeUnpack_Clip value)? clip,
    TResult? Function(BridgeUnpack_Layer value)? layer,
  }) {
    final _that = this;
    switch (_that) {
      case BridgeUnpack_Project() when project != null:
        return project(_that);
      case BridgeUnpack_Library() when library_ != null:
        return library_(_that);
      case BridgeUnpack_Clip() when clip != null:
        return clip(_that);
      case BridgeUnpack_Layer() when layer != null:
        return layer(_that);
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
    TResult Function(UuidValue composition, int frame, UuidValue? track)?
        project,
    TResult Function(String path, int frame, UuidValue? track)? library_,
    TResult Function(UuidValue clip)? clip,
    TResult Function(UuidValue layer)? layer,
    required TResult orElse(),
  }) {
    final _that = this;
    switch (_that) {
      case BridgeUnpack_Project() when project != null:
        return project(_that.composition, _that.frame, _that.track);
      case BridgeUnpack_Library() when library_ != null:
        return library_(_that.path, _that.frame, _that.track);
      case BridgeUnpack_Clip() when clip != null:
        return clip(_that.clip);
      case BridgeUnpack_Layer() when layer != null:
        return layer(_that.layer);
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
    required TResult Function(
            UuidValue composition, int frame, UuidValue? track)
        project,
    required TResult Function(String path, int frame, UuidValue? track)
        library_,
    required TResult Function(UuidValue clip) clip,
    required TResult Function(UuidValue layer) layer,
  }) {
    final _that = this;
    switch (_that) {
      case BridgeUnpack_Project():
        return project(_that.composition, _that.frame, _that.track);
      case BridgeUnpack_Library():
        return library_(_that.path, _that.frame, _that.track);
      case BridgeUnpack_Clip():
        return clip(_that.clip);
      case BridgeUnpack_Layer():
        return layer(_that.layer);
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
    TResult? Function(UuidValue composition, int frame, UuidValue? track)?
        project,
    TResult? Function(String path, int frame, UuidValue? track)? library_,
    TResult? Function(UuidValue clip)? clip,
    TResult? Function(UuidValue layer)? layer,
  }) {
    final _that = this;
    switch (_that) {
      case BridgeUnpack_Project() when project != null:
        return project(_that.composition, _that.frame, _that.track);
      case BridgeUnpack_Library() when library_ != null:
        return library_(_that.path, _that.frame, _that.track);
      case BridgeUnpack_Clip() when clip != null:
        return clip(_that.clip);
      case BridgeUnpack_Layer() when layer != null:
        return layer(_that.layer);
      case _:
        return null;
    }
  }
}

/// @nodoc

class BridgeUnpack_Project extends BridgeUnpack {
  const BridgeUnpack_Project(
      {required this.composition, required this.frame, this.track})
      : super._();

  final UuidValue composition;
  final int frame;
  final UuidValue? track;

  /// Create a copy of BridgeUnpack
  /// with the given fields replaced by the non-null parameter values.
  @JsonKey(includeFromJson: false, includeToJson: false)
  @pragma('vm:prefer-inline')
  $BridgeUnpack_ProjectCopyWith<BridgeUnpack_Project> get copyWith =>
      _$BridgeUnpack_ProjectCopyWithImpl<BridgeUnpack_Project>(
          this, _$identity);

  @override
  bool operator ==(Object other) {
    return identical(this, other) ||
        (other.runtimeType == runtimeType &&
            other is BridgeUnpack_Project &&
            (identical(other.composition, composition) ||
                other.composition == composition) &&
            (identical(other.frame, frame) || other.frame == frame) &&
            (identical(other.track, track) || other.track == track));
  }

  @override
  int get hashCode => Object.hash(runtimeType, composition, frame, track);

  @override
  String toString() {
    return 'BridgeUnpack.project(composition: $composition, frame: $frame, track: $track)';
  }
}

/// @nodoc
abstract mixin class $BridgeUnpack_ProjectCopyWith<$Res>
    implements $BridgeUnpackCopyWith<$Res> {
  factory $BridgeUnpack_ProjectCopyWith(BridgeUnpack_Project value,
          $Res Function(BridgeUnpack_Project) _then) =
      _$BridgeUnpack_ProjectCopyWithImpl;
  @useResult
  $Res call({UuidValue composition, int frame, UuidValue? track});
}

/// @nodoc
class _$BridgeUnpack_ProjectCopyWithImpl<$Res>
    implements $BridgeUnpack_ProjectCopyWith<$Res> {
  _$BridgeUnpack_ProjectCopyWithImpl(this._self, this._then);

  final BridgeUnpack_Project _self;
  final $Res Function(BridgeUnpack_Project) _then;

  /// Create a copy of BridgeUnpack
  /// with the given fields replaced by the non-null parameter values.
  @pragma('vm:prefer-inline')
  $Res call({
    Object? composition = null,
    Object? frame = null,
    Object? track = freezed,
  }) {
    return _then(BridgeUnpack_Project(
      composition: null == composition
          ? _self.composition
          : composition // ignore: cast_nullable_to_non_nullable
              as UuidValue,
      frame: null == frame
          ? _self.frame
          : frame // ignore: cast_nullable_to_non_nullable
              as int,
      track: freezed == track
          ? _self.track
          : track // ignore: cast_nullable_to_non_nullable
              as UuidValue?,
    ));
  }
}

/// @nodoc

class BridgeUnpack_Library extends BridgeUnpack {
  const BridgeUnpack_Library(
      {required this.path, required this.frame, this.track})
      : super._();

  final String path;
  final int frame;
  final UuidValue? track;

  /// Create a copy of BridgeUnpack
  /// with the given fields replaced by the non-null parameter values.
  @JsonKey(includeFromJson: false, includeToJson: false)
  @pragma('vm:prefer-inline')
  $BridgeUnpack_LibraryCopyWith<BridgeUnpack_Library> get copyWith =>
      _$BridgeUnpack_LibraryCopyWithImpl<BridgeUnpack_Library>(
          this, _$identity);

  @override
  bool operator ==(Object other) {
    return identical(this, other) ||
        (other.runtimeType == runtimeType &&
            other is BridgeUnpack_Library &&
            (identical(other.path, path) || other.path == path) &&
            (identical(other.frame, frame) || other.frame == frame) &&
            (identical(other.track, track) || other.track == track));
  }

  @override
  int get hashCode => Object.hash(runtimeType, path, frame, track);

  @override
  String toString() {
    return 'BridgeUnpack.library_(path: $path, frame: $frame, track: $track)';
  }
}

/// @nodoc
abstract mixin class $BridgeUnpack_LibraryCopyWith<$Res>
    implements $BridgeUnpackCopyWith<$Res> {
  factory $BridgeUnpack_LibraryCopyWith(BridgeUnpack_Library value,
          $Res Function(BridgeUnpack_Library) _then) =
      _$BridgeUnpack_LibraryCopyWithImpl;
  @useResult
  $Res call({String path, int frame, UuidValue? track});
}

/// @nodoc
class _$BridgeUnpack_LibraryCopyWithImpl<$Res>
    implements $BridgeUnpack_LibraryCopyWith<$Res> {
  _$BridgeUnpack_LibraryCopyWithImpl(this._self, this._then);

  final BridgeUnpack_Library _self;
  final $Res Function(BridgeUnpack_Library) _then;

  /// Create a copy of BridgeUnpack
  /// with the given fields replaced by the non-null parameter values.
  @pragma('vm:prefer-inline')
  $Res call({
    Object? path = null,
    Object? frame = null,
    Object? track = freezed,
  }) {
    return _then(BridgeUnpack_Library(
      path: null == path
          ? _self.path
          : path // ignore: cast_nullable_to_non_nullable
              as String,
      frame: null == frame
          ? _self.frame
          : frame // ignore: cast_nullable_to_non_nullable
              as int,
      track: freezed == track
          ? _self.track
          : track // ignore: cast_nullable_to_non_nullable
              as UuidValue?,
    ));
  }
}

/// @nodoc

class BridgeUnpack_Clip extends BridgeUnpack {
  const BridgeUnpack_Clip({required this.clip}) : super._();

  final UuidValue clip;

  /// Create a copy of BridgeUnpack
  /// with the given fields replaced by the non-null parameter values.
  @JsonKey(includeFromJson: false, includeToJson: false)
  @pragma('vm:prefer-inline')
  $BridgeUnpack_ClipCopyWith<BridgeUnpack_Clip> get copyWith =>
      _$BridgeUnpack_ClipCopyWithImpl<BridgeUnpack_Clip>(this, _$identity);

  @override
  bool operator ==(Object other) {
    return identical(this, other) ||
        (other.runtimeType == runtimeType &&
            other is BridgeUnpack_Clip &&
            (identical(other.clip, clip) || other.clip == clip));
  }

  @override
  int get hashCode => Object.hash(runtimeType, clip);

  @override
  String toString() {
    return 'BridgeUnpack.clip(clip: $clip)';
  }
}

/// @nodoc
abstract mixin class $BridgeUnpack_ClipCopyWith<$Res>
    implements $BridgeUnpackCopyWith<$Res> {
  factory $BridgeUnpack_ClipCopyWith(
          BridgeUnpack_Clip value, $Res Function(BridgeUnpack_Clip) _then) =
      _$BridgeUnpack_ClipCopyWithImpl;
  @useResult
  $Res call({UuidValue clip});
}

/// @nodoc
class _$BridgeUnpack_ClipCopyWithImpl<$Res>
    implements $BridgeUnpack_ClipCopyWith<$Res> {
  _$BridgeUnpack_ClipCopyWithImpl(this._self, this._then);

  final BridgeUnpack_Clip _self;
  final $Res Function(BridgeUnpack_Clip) _then;

  /// Create a copy of BridgeUnpack
  /// with the given fields replaced by the non-null parameter values.
  @pragma('vm:prefer-inline')
  $Res call({
    Object? clip = null,
  }) {
    return _then(BridgeUnpack_Clip(
      clip: null == clip
          ? _self.clip
          : clip // ignore: cast_nullable_to_non_nullable
              as UuidValue,
    ));
  }
}

/// @nodoc

class BridgeUnpack_Layer extends BridgeUnpack {
  const BridgeUnpack_Layer({required this.layer}) : super._();

  final UuidValue layer;

  /// Create a copy of BridgeUnpack
  /// with the given fields replaced by the non-null parameter values.
  @JsonKey(includeFromJson: false, includeToJson: false)
  @pragma('vm:prefer-inline')
  $BridgeUnpack_LayerCopyWith<BridgeUnpack_Layer> get copyWith =>
      _$BridgeUnpack_LayerCopyWithImpl<BridgeUnpack_Layer>(this, _$identity);

  @override
  bool operator ==(Object other) {
    return identical(this, other) ||
        (other.runtimeType == runtimeType &&
            other is BridgeUnpack_Layer &&
            (identical(other.layer, layer) || other.layer == layer));
  }

  @override
  int get hashCode => Object.hash(runtimeType, layer);

  @override
  String toString() {
    return 'BridgeUnpack.layer(layer: $layer)';
  }
}

/// @nodoc
abstract mixin class $BridgeUnpack_LayerCopyWith<$Res>
    implements $BridgeUnpackCopyWith<$Res> {
  factory $BridgeUnpack_LayerCopyWith(
          BridgeUnpack_Layer value, $Res Function(BridgeUnpack_Layer) _then) =
      _$BridgeUnpack_LayerCopyWithImpl;
  @useResult
  $Res call({UuidValue layer});
}

/// @nodoc
class _$BridgeUnpack_LayerCopyWithImpl<$Res>
    implements $BridgeUnpack_LayerCopyWith<$Res> {
  _$BridgeUnpack_LayerCopyWithImpl(this._self, this._then);

  final BridgeUnpack_Layer _self;
  final $Res Function(BridgeUnpack_Layer) _then;

  /// Create a copy of BridgeUnpack
  /// with the given fields replaced by the non-null parameter values.
  @pragma('vm:prefer-inline')
  $Res call({
    Object? layer = null,
  }) {
    return _then(BridgeUnpack_Layer(
      layer: null == layer
          ? _self.layer
          : layer // ignore: cast_nullable_to_non_nullable
              as UuidValue,
    ));
  }
}

// dart format on
