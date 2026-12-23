use serde::ser::{self, Serialize, Serializer};

type Never = std::fmt::Error;
type Fed = Result<(), Never>;

const HELD: usize = 512;

struct Feed<'a> {
    into: &'a mut blake3::Hasher,
    held: [u8; HELD],
    used: usize,
}

pub fn feed<T: Serialize + ?Sized>(into: &mut blake3::Hasher, value: &T) {
    let mut feed = Feed {
        into,
        held: [0; HELD],
        used: 0,
    };
    if value.serialize(&mut feed).is_err() {
        feed.put(b"!");
    }
    feed.flush();
}

impl Feed<'_> {
    fn flush(&mut self) {
        self.into.update(&self.held[..self.used]);
        self.used = 0;
    }

    fn put(&mut self, bytes: &[u8]) {
        if self.used + bytes.len() > HELD {
            self.flush();
        }
        match self.held.get_mut(self.used..self.used + bytes.len()) {
            Some(room) => {
                room.copy_from_slice(bytes);
                self.used += bytes.len();
            }
            None => {
                self.into.update(bytes);
            }
        }
    }

    fn tag(&mut self, tag: u8) -> Fed {
        self.put(&[tag]);
        Ok(())
    }

    fn number(&mut self, tag: u8, bits: u64) -> Fed {
        let mut nine = [tag; 9];
        nine[1..].copy_from_slice(&bits.to_le_bytes());
        self.put(&nine);
        Ok(())
    }

    fn text(&mut self, tag: u8, bytes: &[u8]) -> Fed {
        self.number(tag, bytes.len() as u64)?;
        self.put(bytes);
        Ok(())
    }
}

impl<'a> Serializer for &'a mut Feed<'_> {
    type Ok = ();
    type Error = Never;
    type SerializeSeq = Self;
    type SerializeTuple = Self;
    type SerializeTupleStruct = Self;
    type SerializeTupleVariant = Self;
    type SerializeMap = Self;
    type SerializeStruct = Self;
    type SerializeStructVariant = Self;

    fn is_human_readable(&self) -> bool {
        false
    }

    fn serialize_bool(self, v: bool) -> Fed {
        self.tag(if v { b'T' } else { b'F' })
    }

    fn serialize_i8(self, v: i8) -> Fed {
        self.serialize_i64(v.into())
    }

    fn serialize_i16(self, v: i16) -> Fed {
        self.serialize_i64(v.into())
    }

    fn serialize_i32(self, v: i32) -> Fed {
        self.serialize_i64(v.into())
    }

    fn serialize_i64(self, v: i64) -> Fed {
        self.number(b'i', v as u64)
    }

    fn serialize_i128(self, v: i128) -> Fed {
        self.text(b'I', &v.to_le_bytes())
    }

    fn serialize_u8(self, v: u8) -> Fed {
        self.serialize_u64(v.into())
    }

    fn serialize_u16(self, v: u16) -> Fed {
        self.serialize_u64(v.into())
    }

    fn serialize_u32(self, v: u32) -> Fed {
        self.serialize_u64(v.into())
    }

    fn serialize_u64(self, v: u64) -> Fed {
        self.number(b'u', v)
    }

    fn serialize_u128(self, v: u128) -> Fed {
        self.text(b'U', &v.to_le_bytes())
    }

    fn serialize_f32(self, v: f32) -> Fed {
        self.serialize_f64(v.into())
    }

    fn serialize_f64(self, v: f64) -> Fed {
        self.number(b'f', v.to_bits())
    }

    fn serialize_char(self, v: char) -> Fed {
        self.number(b'c', u32::from(v).into())
    }

    fn serialize_str(self, v: &str) -> Fed {
        self.text(b's', v.as_bytes())
    }

    fn serialize_bytes(self, v: &[u8]) -> Fed {
        self.text(b'b', v)
    }

    fn serialize_none(self) -> Fed {
        self.tag(b'0')
    }

    fn serialize_some<T: Serialize + ?Sized>(self, value: &T) -> Fed {
        self.tag(b'1')?;
        value.serialize(self)
    }

    fn serialize_unit(self) -> Fed {
        self.tag(b'0')
    }

    fn serialize_unit_struct(self, _: &'static str) -> Fed {
        self.tag(b'0')
    }

    fn serialize_unit_variant(self, _: &'static str, _: u32, variant: &'static str) -> Fed {
        self.text(b'v', variant.as_bytes())
    }

    fn serialize_newtype_struct<T: Serialize + ?Sized>(self, _: &'static str, value: &T) -> Fed {
        value.serialize(self)
    }

    fn serialize_newtype_variant<T: Serialize + ?Sized>(
        self,
        _: &'static str,
        _: u32,
        variant: &'static str,
        value: &T,
    ) -> Fed {
        self.text(b'n', variant.as_bytes())?;
        value.serialize(self)
    }

    fn serialize_seq(self, _: Option<usize>) -> Result<Self, Never> {
        self.tag(b'[').map(|()| self)
    }

    fn serialize_tuple(self, _: usize) -> Result<Self, Never> {
        self.tag(b'[').map(|()| self)
    }

    fn serialize_tuple_struct(self, _: &'static str, _: usize) -> Result<Self, Never> {
        self.tag(b'[').map(|()| self)
    }

    fn serialize_tuple_variant(
        self,
        _: &'static str,
        _: u32,
        variant: &'static str,
        _: usize,
    ) -> Result<Self, Never> {
        self.text(b'(', variant.as_bytes()).map(|()| self)
    }

    fn serialize_map(self, _: Option<usize>) -> Result<Self, Never> {
        self.tag(b'{').map(|()| self)
    }

    fn serialize_struct(self, _: &'static str, _: usize) -> Result<Self, Never> {
        self.tag(b'{').map(|()| self)
    }

    fn serialize_struct_variant(
        self,
        _: &'static str,
        _: u32,
        variant: &'static str,
        _: usize,
    ) -> Result<Self, Never> {
        self.text(b'<', variant.as_bytes()).map(|()| self)
    }
}

macro_rules! listed {
    ($($kind:ident $call:ident),*) => {$(
        impl ser::$kind for &mut Feed<'_> {
            type Ok = ();
            type Error = Never;

            fn $call<T: Serialize + ?Sized>(&mut self, value: &T) -> Fed {
                value.serialize(&mut **self)
            }

            fn end(self) -> Fed {
                self.tag(b']')
            }
        }
    )*};
}

macro_rules! named {
    ($($kind:ident),*) => {$(
        impl ser::$kind for &mut Feed<'_> {
            type Ok = ();
            type Error = Never;

            fn serialize_field<T: Serialize + ?Sized>(
                &mut self,
                name: &'static str,
                value: &T,
            ) -> Fed {
                self.serialize_str(name)?;
                value.serialize(&mut **self)
            }

            fn end(self) -> Fed {
                self.tag(b']')
            }
        }
    )*};
}

listed!(
    SerializeSeq serialize_element,
    SerializeTuple serialize_element,
    SerializeTupleStruct serialize_field,
    SerializeTupleVariant serialize_field
);
named!(SerializeStruct, SerializeStructVariant);

impl ser::SerializeMap for &mut Feed<'_> {
    type Ok = ();
    type Error = Never;

    fn serialize_key<T: Serialize + ?Sized>(&mut self, key: &T) -> Fed {
        key.serialize(&mut **self)
    }

    fn serialize_value<T: Serialize + ?Sized>(&mut self, value: &T) -> Fed {
        value.serialize(&mut **self)
    }

    fn end(self) -> Fed {
        self.tag(b']')
    }
}

#[cfg(test)]
mod tests {
    use super::{feed, HELD};
    use serde::Serialize;
    use serde_json::json;
    use std::collections::HashSet;

    fn named<T: Serialize + ?Sized>(value: &T) -> [u8; 32] {
        let mut h = blake3::Hasher::new();
        feed(&mut h, value);
        *h.finalize().as_bytes()
    }

    #[derive(Serialize)]
    struct Row {
        #[serde(skip_serializing_if = "Option::is_none")]
        a: Option<f64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        b: Option<f64>,
        #[serde(flatten)]
        extra: serde_json::Map<String, serde_json::Value>,
    }

    fn row(a: Option<f64>, b: Option<f64>) -> Row {
        let extra = serde_json::Map::new();
        Row { a, b, extra }
    }

    #[test]
    fn values_that_read_differently_are_named_differently() {
        let long = "x".repeat(2 * HELD);
        let mut seen = HashSet::from([
            named(&row(Some(1.0), None)),
            named(&row(None, Some(1.0))),
            named(&row(Some(0.1 + 0.2), None)),
            named(&row(Some(0.3), None)),
        ]);
        let values = [
            json!(null),
            json!(0),
            json!(0.0),
            json!(-1),
            json!(""),
            json!("0"),
            json!([]),
            json!({}),
            json!([[], []]),
            json!([[[]]]),
            json!(["ab", "c"]),
            json!(["a", "bc"]),
            json!({"a": "b"}),
            json!(["a", "b"]),
            json!(long),
            json!(format!("{long}x")),
        ];
        for value in &values {
            seen.insert(named(value));
        }
        assert_eq!(seen.len(), 4 + values.len());
    }

    #[test]
    fn the_same_value_has_one_name() {
        let made = || row(Some(2.5), Some(f64::NAN));
        assert_eq!(named(&made()), named(&made()));
        assert_ne!(named(&made()), named(&row(Some(2.5), None)));
    }
}
