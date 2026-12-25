use serde::ser::{self, Serialize};
use std::cell::Cell;

use crate::ops::{Op, OpError};
use crate::read_json::read_with_blank_numbers_as_zero;

pub(crate) fn finite(op: Op) -> Result<Op, OpError> {
    if all_finite(&op) {
        return Ok(op);
    }
    let text = serde_json::to_string(&op).map_err(|_| OpError::NotFinite)?;
    read_with_blank_numbers_as_zero(&text).map_err(|_| OpError::NotFinite)
}

fn all_finite<T: Serialize + ?Sized>(value: &T) -> bool {
    let look = Look {
        optional: false,
        zeros: None,
    };
    value.serialize(look).is_ok()
}

pub(crate) fn negative_zeros<T: Serialize + ?Sized>(value: &T) -> Option<Vec<u32>> {
    let zeros = Zeros::default();
    let look = Look {
        optional: false,
        zeros: Some(&zeros),
    };
    value.serialize(look).ok()?;
    Some(zeros.negative.take())
}

#[derive(Default)]
struct Zeros {
    numbers: Cell<u32>,
    negative: Cell<Vec<u32>>,
}

impl Zeros {
    fn see(&self, v: f64) {
        let place = self.numbers.get();
        self.numbers.set(place.wrapping_add(1));
        if v == 0.0 && v.is_sign_negative() {
            let mut negative = self.negative.take();
            negative.push(place);
            self.negative.set(negative);
        }
    }
}

#[derive(Debug, thiserror::Error)]
#[error("not a finite number")]
struct NotFinite;

impl ser::Error for NotFinite {
    fn custom<T: std::fmt::Display>(_: T) -> Self {
        NotFinite
    }
}

#[derive(Clone, Copy)]
struct Look<'a> {
    optional: bool,
    zeros: Option<&'a Zeros>,
}

impl Look<'_> {
    fn inside(self) -> Self {
        Look {
            optional: false,
            ..self
        }
    }
}

macro_rules! passes {
    ($($name:ident: $kind:ty),* $(,)?) => {
        $(fn $name(self, _: $kind) -> Result<(), NotFinite> {
            Ok(())
        })*
    };
}

macro_rules! looks_inside {
    ($($kind:ident::$name:ident),* $(,)?) => {
        $(impl ser::$kind for Look<'_> {
            type Ok = ();
            type Error = NotFinite;
            fn $name<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), NotFinite> {
                value.serialize(self.inside())
            }
            fn end(self) -> Result<(), NotFinite> {
                Ok(())
            }
        })*
    };
}

looks_inside!(
    SerializeSeq::serialize_element,
    SerializeTuple::serialize_element,
    SerializeTupleStruct::serialize_field,
    SerializeTupleVariant::serialize_field,
);

macro_rules! looks_inside_named {
    ($($kind:ident),* $(,)?) => {
        $(impl ser::$kind for Look<'_> {
            type Ok = ();
            type Error = NotFinite;
            fn serialize_field<T: Serialize + ?Sized>(
                &mut self,
                _: &'static str,
                value: &T,
            ) -> Result<(), NotFinite> {
                value.serialize(self.inside())
            }
            fn end(self) -> Result<(), NotFinite> {
                Ok(())
            }
        })*
    };
}

looks_inside_named!(SerializeStruct, SerializeStructVariant);

impl ser::SerializeMap for Look<'_> {
    type Ok = ();
    type Error = NotFinite;
    fn serialize_key<T: Serialize + ?Sized>(&mut self, _: &T) -> Result<(), NotFinite> {
        Ok(())
    }
    fn serialize_value<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), NotFinite> {
        value.serialize(self.inside())
    }
    fn end(self) -> Result<(), NotFinite> {
        Ok(())
    }
}

impl ser::Serializer for Look<'_> {
    type Ok = ();
    type Error = NotFinite;
    type SerializeSeq = Self;
    type SerializeTuple = Self;
    type SerializeTupleStruct = Self;
    type SerializeTupleVariant = Self;
    type SerializeMap = Self;
    type SerializeStruct = Self;
    type SerializeStructVariant = Self;

    passes!(
        serialize_bool: bool,
        serialize_i8: i8,
        serialize_i16: i16,
        serialize_i32: i32,
        serialize_i64: i64,
        serialize_i128: i128,
        serialize_u8: u8,
        serialize_u16: u16,
        serialize_u32: u32,
        serialize_u64: u64,
        serialize_u128: u128,
        serialize_char: char,
        serialize_str: &str,
        serialize_bytes: &[u8],
        serialize_unit_struct: &'static str,
    );

    fn serialize_f32(self, v: f32) -> Result<(), NotFinite> {
        self.serialize_f64(f64::from(v))
    }

    fn serialize_f64(self, v: f64) -> Result<(), NotFinite> {
        if let Some(zeros) = self.zeros {
            zeros.see(v);
            return Ok(());
        }
        if v.is_finite() || self.optional {
            Ok(())
        } else {
            Err(NotFinite)
        }
    }

    fn collect_str<T: std::fmt::Display + ?Sized>(self, _: &T) -> Result<(), NotFinite> {
        Ok(())
    }

    fn serialize_none(self) -> Result<(), NotFinite> {
        Ok(())
    }

    fn serialize_some<T: Serialize + ?Sized>(self, value: &T) -> Result<(), NotFinite> {
        value.serialize(Look {
            optional: true,
            ..self
        })
    }

    fn serialize_unit(self) -> Result<(), NotFinite> {
        Ok(())
    }

    fn serialize_unit_variant(
        self,
        _: &'static str,
        _: u32,
        _: &'static str,
    ) -> Result<(), NotFinite> {
        Ok(())
    }

    fn serialize_newtype_struct<T: Serialize + ?Sized>(
        self,
        _: &'static str,
        value: &T,
    ) -> Result<(), NotFinite> {
        value.serialize(self)
    }

    fn serialize_newtype_variant<T: Serialize + ?Sized>(
        self,
        _: &'static str,
        _: u32,
        _: &'static str,
        value: &T,
    ) -> Result<(), NotFinite> {
        value.serialize(self.inside())
    }

    fn serialize_seq(self, _: Option<usize>) -> Result<Self, NotFinite> {
        Ok(self.inside())
    }

    fn serialize_tuple(self, _: usize) -> Result<Self, NotFinite> {
        Ok(self.inside())
    }

    fn serialize_tuple_struct(self, _: &'static str, _: usize) -> Result<Self, NotFinite> {
        Ok(self.inside())
    }

    fn serialize_tuple_variant(
        self,
        _: &'static str,
        _: u32,
        _: &'static str,
        _: usize,
    ) -> Result<Self, NotFinite> {
        Ok(self.inside())
    }

    fn serialize_map(self, _: Option<usize>) -> Result<Self, NotFinite> {
        Ok(self.inside())
    }

    fn serialize_struct(self, _: &'static str, _: usize) -> Result<Self, NotFinite> {
        Ok(self.inside())
    }

    fn serialize_struct_variant(
        self,
        _: &'static str,
        _: u32,
        _: &'static str,
        _: usize,
    ) -> Result<Self, NotFinite> {
        Ok(self.inside())
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::anim::Animation;
    use crate::model::{Document, LinearColour, ProjectItem, SolidDef, TransformProp};
    use crate::store::DocumentStore;
    use uuid::Uuid;

    fn moved_to(x: f64) -> Op {
        Op::SetTransformProperty {
            comp: Uuid::nil(),
            layer: Uuid::nil(),
            prop: TransformProp::PositionX,
            animation: Animation::Static(x),
        }
    }

    #[test]
    fn an_edit_never_holds_a_number_that_cannot_be_sent() {
        for x in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            let ops = |x| Op::Batch {
                ops: vec![moved_to(7.0), moved_to(x)],
            };
            let kept = finite(ops(x)).unwrap();
            assert_eq!(kept, ops(0.0));
            let sent = serde_json::to_string(&kept).unwrap();
            assert_eq!(serde_json::from_str::<Op>(&sent).unwrap(), kept);
        }
        assert_eq!(finite(moved_to(5.0)).unwrap(), moved_to(5.0));
    }

    #[test]
    fn a_change_that_is_not_a_number_can_still_be_read_elsewhere() {
        let store = DocumentStore::new(Document::new());
        let item = ProjectItem::Solid(SolidDef {
            id: Uuid::nil(),
            name: "red".into(),
            colour: LinearColour([1.0, f32::NAN, f32::INFINITY, 1.0]),
            width: 1,
            height: 1,
            extra: Default::default(),
        });
        store
            .commit(Op::AddItem {
                index: 0,
                item: Box::new(item),
            })
            .unwrap();
        let here = store.snapshot();
        let sent = serde_json::to_string(&*here).unwrap();
        assert_eq!(serde_json::from_str::<Document>(&sent).unwrap(), *here);
        assert!(matches!(
            &here.items[..],
            [ProjectItem::Solid(solid)] if solid.colour == LinearColour([1.0, 0.0, 0.0, 1.0])
        ));
    }

    #[test]
    fn an_empty_reading_is_left_alone() {
        assert!(all_finite(&(Some(f64::NEG_INFINITY), None::<f32>, "x")));
        assert!(!all_finite(&vec![Some([f32::NAN])]));
    }
}
