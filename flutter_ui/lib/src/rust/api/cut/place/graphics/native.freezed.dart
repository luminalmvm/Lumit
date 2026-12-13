// GENERATED CODE - DO NOT MODIFY BY HAND
// coverage:ignore-file
// ignore_for_file: type=lint
// ignore_for_file: unused_element, deprecated_member_use, deprecated_member_use_from_same_package, use_function_type_syntax_for_parameters, unnecessary_const, avoid_init_to_null, invalid_override_different_default_values_named, prefer_expression_function_bodies, annotate_overrides, invalid_annotation_target, unnecessary_question_mark

part of 'native.dart';

// **************************************************************************
// FreezedGenerator
// **************************************************************************

// dart format off
T _$identity<T>(T value) => value;

/// @nodoc
mixin _$BridgeArtwork {
  @override
  bool operator ==(Object other) {
    return identical(this, other) ||
        (other.runtimeType == runtimeType && other is BridgeArtwork);
  }

  @override
  int get hashCode => runtimeType.hashCode;

  @override
  String toString() {
    return 'BridgeArtwork()';
  }
}

/// @nodoc
class $BridgeArtworkCopyWith<$Res> {
  $BridgeArtworkCopyWith(BridgeArtwork _, $Res Function(BridgeArtwork) __);
}

/// Adds pattern-matching-related methods to [BridgeArtwork].
extension BridgeArtworkPatterns on BridgeArtwork {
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
    TResult Function(BridgeArtwork_Title value)? title,
    TResult Function(BridgeArtwork_Rectangle value)? rectangle,
    TResult Function(BridgeArtwork_Text value)? text,
    TResult Function(BridgeArtwork_Shape value)? shape,
    required TResult orElse(),
  }) {
    final _that = this;
    switch (_that) {
      case BridgeArtwork_Title() when title != null:
        return title(_that);
      case BridgeArtwork_Rectangle() when rectangle != null:
        return rectangle(_that);
      case BridgeArtwork_Text() when text != null:
        return text(_that);
      case BridgeArtwork_Shape() when shape != null:
        return shape(_that);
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
    required TResult Function(BridgeArtwork_Title value) title,
    required TResult Function(BridgeArtwork_Rectangle value) rectangle,
    required TResult Function(BridgeArtwork_Text value) text,
    required TResult Function(BridgeArtwork_Shape value) shape,
  }) {
    final _that = this;
    switch (_that) {
      case BridgeArtwork_Title():
        return title(_that);
      case BridgeArtwork_Rectangle():
        return rectangle(_that);
      case BridgeArtwork_Text():
        return text(_that);
      case BridgeArtwork_Shape():
        return shape(_that);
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
    TResult? Function(BridgeArtwork_Title value)? title,
    TResult? Function(BridgeArtwork_Rectangle value)? rectangle,
    TResult? Function(BridgeArtwork_Text value)? text,
    TResult? Function(BridgeArtwork_Shape value)? shape,
  }) {
    final _that = this;
    switch (_that) {
      case BridgeArtwork_Title() when title != null:
        return title(_that);
      case BridgeArtwork_Rectangle() when rectangle != null:
        return rectangle(_that);
      case BridgeArtwork_Text() when text != null:
        return text(_that);
      case BridgeArtwork_Shape() when shape != null:
        return shape(_that);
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
    TResult Function(String name)? title,
    TResult Function(String name)? rectangle,
    TResult Function(BridgeTextDocument document, double x, double y)? text,
    TResult Function(String name, List<BridgeShapeItem> contents)? shape,
    required TResult orElse(),
  }) {
    final _that = this;
    switch (_that) {
      case BridgeArtwork_Title() when title != null:
        return title(_that.name);
      case BridgeArtwork_Rectangle() when rectangle != null:
        return rectangle(_that.name);
      case BridgeArtwork_Text() when text != null:
        return text(_that.document, _that.x, _that.y);
      case BridgeArtwork_Shape() when shape != null:
        return shape(_that.name, _that.contents);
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
    required TResult Function(String name) title,
    required TResult Function(String name) rectangle,
    required TResult Function(BridgeTextDocument document, double x, double y)
        text,
    required TResult Function(String name, List<BridgeShapeItem> contents)
        shape,
  }) {
    final _that = this;
    switch (_that) {
      case BridgeArtwork_Title():
        return title(_that.name);
      case BridgeArtwork_Rectangle():
        return rectangle(_that.name);
      case BridgeArtwork_Text():
        return text(_that.document, _that.x, _that.y);
      case BridgeArtwork_Shape():
        return shape(_that.name, _that.contents);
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
    TResult? Function(String name)? title,
    TResult? Function(String name)? rectangle,
    TResult? Function(BridgeTextDocument document, double x, double y)? text,
    TResult? Function(String name, List<BridgeShapeItem> contents)? shape,
  }) {
    final _that = this;
    switch (_that) {
      case BridgeArtwork_Title() when title != null:
        return title(_that.name);
      case BridgeArtwork_Rectangle() when rectangle != null:
        return rectangle(_that.name);
      case BridgeArtwork_Text() when text != null:
        return text(_that.document, _that.x, _that.y);
      case BridgeArtwork_Shape() when shape != null:
        return shape(_that.name, _that.contents);
      case _:
        return null;
    }
  }
}

/// @nodoc

class BridgeArtwork_Title extends BridgeArtwork {
  const BridgeArtwork_Title({required this.name}) : super._();

  final String name;

  /// Create a copy of BridgeArtwork
  /// with the given fields replaced by the non-null parameter values.
  @JsonKey(includeFromJson: false, includeToJson: false)
  @pragma('vm:prefer-inline')
  $BridgeArtwork_TitleCopyWith<BridgeArtwork_Title> get copyWith =>
      _$BridgeArtwork_TitleCopyWithImpl<BridgeArtwork_Title>(this, _$identity);

  @override
  bool operator ==(Object other) {
    return identical(this, other) ||
        (other.runtimeType == runtimeType &&
            other is BridgeArtwork_Title &&
            (identical(other.name, name) || other.name == name));
  }

  @override
  int get hashCode => Object.hash(runtimeType, name);

  @override
  String toString() {
    return 'BridgeArtwork.title(name: $name)';
  }
}

/// @nodoc
abstract mixin class $BridgeArtwork_TitleCopyWith<$Res>
    implements $BridgeArtworkCopyWith<$Res> {
  factory $BridgeArtwork_TitleCopyWith(
          BridgeArtwork_Title value, $Res Function(BridgeArtwork_Title) _then) =
      _$BridgeArtwork_TitleCopyWithImpl;
  @useResult
  $Res call({String name});
}

/// @nodoc
class _$BridgeArtwork_TitleCopyWithImpl<$Res>
    implements $BridgeArtwork_TitleCopyWith<$Res> {
  _$BridgeArtwork_TitleCopyWithImpl(this._self, this._then);

  final BridgeArtwork_Title _self;
  final $Res Function(BridgeArtwork_Title) _then;

  /// Create a copy of BridgeArtwork
  /// with the given fields replaced by the non-null parameter values.
  @pragma('vm:prefer-inline')
  $Res call({
    Object? name = null,
  }) {
    return _then(BridgeArtwork_Title(
      name: null == name
          ? _self.name
          : name // ignore: cast_nullable_to_non_nullable
              as String,
    ));
  }
}

/// @nodoc

class BridgeArtwork_Rectangle extends BridgeArtwork {
  const BridgeArtwork_Rectangle({required this.name}) : super._();

  final String name;

  /// Create a copy of BridgeArtwork
  /// with the given fields replaced by the non-null parameter values.
  @JsonKey(includeFromJson: false, includeToJson: false)
  @pragma('vm:prefer-inline')
  $BridgeArtwork_RectangleCopyWith<BridgeArtwork_Rectangle> get copyWith =>
      _$BridgeArtwork_RectangleCopyWithImpl<BridgeArtwork_Rectangle>(
          this, _$identity);

  @override
  bool operator ==(Object other) {
    return identical(this, other) ||
        (other.runtimeType == runtimeType &&
            other is BridgeArtwork_Rectangle &&
            (identical(other.name, name) || other.name == name));
  }

  @override
  int get hashCode => Object.hash(runtimeType, name);

  @override
  String toString() {
    return 'BridgeArtwork.rectangle(name: $name)';
  }
}

/// @nodoc
abstract mixin class $BridgeArtwork_RectangleCopyWith<$Res>
    implements $BridgeArtworkCopyWith<$Res> {
  factory $BridgeArtwork_RectangleCopyWith(BridgeArtwork_Rectangle value,
          $Res Function(BridgeArtwork_Rectangle) _then) =
      _$BridgeArtwork_RectangleCopyWithImpl;
  @useResult
  $Res call({String name});
}

/// @nodoc
class _$BridgeArtwork_RectangleCopyWithImpl<$Res>
    implements $BridgeArtwork_RectangleCopyWith<$Res> {
  _$BridgeArtwork_RectangleCopyWithImpl(this._self, this._then);

  final BridgeArtwork_Rectangle _self;
  final $Res Function(BridgeArtwork_Rectangle) _then;

  /// Create a copy of BridgeArtwork
  /// with the given fields replaced by the non-null parameter values.
  @pragma('vm:prefer-inline')
  $Res call({
    Object? name = null,
  }) {
    return _then(BridgeArtwork_Rectangle(
      name: null == name
          ? _self.name
          : name // ignore: cast_nullable_to_non_nullable
              as String,
    ));
  }
}

/// @nodoc

class BridgeArtwork_Text extends BridgeArtwork {
  const BridgeArtwork_Text(
      {required this.document, required this.x, required this.y})
      : super._();

  final BridgeTextDocument document;
  final double x;
  final double y;

  /// Create a copy of BridgeArtwork
  /// with the given fields replaced by the non-null parameter values.
  @JsonKey(includeFromJson: false, includeToJson: false)
  @pragma('vm:prefer-inline')
  $BridgeArtwork_TextCopyWith<BridgeArtwork_Text> get copyWith =>
      _$BridgeArtwork_TextCopyWithImpl<BridgeArtwork_Text>(this, _$identity);

  @override
  bool operator ==(Object other) {
    return identical(this, other) ||
        (other.runtimeType == runtimeType &&
            other is BridgeArtwork_Text &&
            (identical(other.document, document) ||
                other.document == document) &&
            (identical(other.x, x) || other.x == x) &&
            (identical(other.y, y) || other.y == y));
  }

  @override
  int get hashCode => Object.hash(runtimeType, document, x, y);

  @override
  String toString() {
    return 'BridgeArtwork.text(document: $document, x: $x, y: $y)';
  }
}

/// @nodoc
abstract mixin class $BridgeArtwork_TextCopyWith<$Res>
    implements $BridgeArtworkCopyWith<$Res> {
  factory $BridgeArtwork_TextCopyWith(
          BridgeArtwork_Text value, $Res Function(BridgeArtwork_Text) _then) =
      _$BridgeArtwork_TextCopyWithImpl;
  @useResult
  $Res call({BridgeTextDocument document, double x, double y});
}

/// @nodoc
class _$BridgeArtwork_TextCopyWithImpl<$Res>
    implements $BridgeArtwork_TextCopyWith<$Res> {
  _$BridgeArtwork_TextCopyWithImpl(this._self, this._then);

  final BridgeArtwork_Text _self;
  final $Res Function(BridgeArtwork_Text) _then;

  /// Create a copy of BridgeArtwork
  /// with the given fields replaced by the non-null parameter values.
  @pragma('vm:prefer-inline')
  $Res call({
    Object? document = null,
    Object? x = null,
    Object? y = null,
  }) {
    return _then(BridgeArtwork_Text(
      document: null == document
          ? _self.document
          : document // ignore: cast_nullable_to_non_nullable
              as BridgeTextDocument,
      x: null == x
          ? _self.x
          : x // ignore: cast_nullable_to_non_nullable
              as double,
      y: null == y
          ? _self.y
          : y // ignore: cast_nullable_to_non_nullable
              as double,
    ));
  }
}

/// @nodoc

class BridgeArtwork_Shape extends BridgeArtwork {
  const BridgeArtwork_Shape(
      {required this.name, required final List<BridgeShapeItem> contents})
      : _contents = contents,
        super._();

  final String name;
  final List<BridgeShapeItem> _contents;
  List<BridgeShapeItem> get contents {
    if (_contents is EqualUnmodifiableListView) return _contents;
    // ignore: implicit_dynamic_type
    return EqualUnmodifiableListView(_contents);
  }

  /// Create a copy of BridgeArtwork
  /// with the given fields replaced by the non-null parameter values.
  @JsonKey(includeFromJson: false, includeToJson: false)
  @pragma('vm:prefer-inline')
  $BridgeArtwork_ShapeCopyWith<BridgeArtwork_Shape> get copyWith =>
      _$BridgeArtwork_ShapeCopyWithImpl<BridgeArtwork_Shape>(this, _$identity);

  @override
  bool operator ==(Object other) {
    return identical(this, other) ||
        (other.runtimeType == runtimeType &&
            other is BridgeArtwork_Shape &&
            (identical(other.name, name) || other.name == name) &&
            const DeepCollectionEquality().equals(other._contents, _contents));
  }

  @override
  int get hashCode => Object.hash(
      runtimeType, name, const DeepCollectionEquality().hash(_contents));

  @override
  String toString() {
    return 'BridgeArtwork.shape(name: $name, contents: $contents)';
  }
}

/// @nodoc
abstract mixin class $BridgeArtwork_ShapeCopyWith<$Res>
    implements $BridgeArtworkCopyWith<$Res> {
  factory $BridgeArtwork_ShapeCopyWith(
          BridgeArtwork_Shape value, $Res Function(BridgeArtwork_Shape) _then) =
      _$BridgeArtwork_ShapeCopyWithImpl;
  @useResult
  $Res call({String name, List<BridgeShapeItem> contents});
}

/// @nodoc
class _$BridgeArtwork_ShapeCopyWithImpl<$Res>
    implements $BridgeArtwork_ShapeCopyWith<$Res> {
  _$BridgeArtwork_ShapeCopyWithImpl(this._self, this._then);

  final BridgeArtwork_Shape _self;
  final $Res Function(BridgeArtwork_Shape) _then;

  /// Create a copy of BridgeArtwork
  /// with the given fields replaced by the non-null parameter values.
  @pragma('vm:prefer-inline')
  $Res call({
    Object? name = null,
    Object? contents = null,
  }) {
    return _then(BridgeArtwork_Shape(
      name: null == name
          ? _self.name
          : name // ignore: cast_nullable_to_non_nullable
              as String,
      contents: null == contents
          ? _self._contents
          : contents // ignore: cast_nullable_to_non_nullable
              as List<BridgeShapeItem>,
    ));
  }
}

// dart format on
