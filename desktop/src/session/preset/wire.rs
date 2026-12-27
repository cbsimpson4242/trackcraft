// SPDX-License-Identifier: GPL-3.0-or-later
//! Reads what another version wrote. Projects refuse fields that they do not
//! know, and so do all parts of one. A preset is read with the same types, but
//! what they do not know is left out and reported instead.
use serde::de::{
    value::StringDeserializer, DeserializeOwned, DeserializeSeed, Deserializer, EnumAccess, Error,
    IntoDeserializer, MapAccess, SeqAccess, VariantAccess, Visitor,
};
use serde_json::{Error as Bad, Map, Value};
use std::cell::RefCell;

/// The value with everything that it knows of what is there, and the names of
/// the rest.
pub fn read<T: DeserializeOwned>(value: Value, unknown: &mut Vec<String>) -> Result<T, Bad> {
    let lost = RefCell::new(vec![]);
    let out = T::deserialize(Reader {
        value,
        lost: &lost,
        known: None,
    });
    unknown.append(&mut lost.into_inner());
    out
}

struct Reader<'a> {
    value: Value,
    lost: &'a RefCell<Vec<String>>,
    /// The fields of the structure that is read, if it is one.
    known: Option<&'static [&'static str]>,
}
impl<'a> Reader<'a> {
    fn of(value: Value, lost: &'a RefCell<Vec<String>>) -> Self {
        Self {
            value,
            lost,
            known: None,
        }
    }
    fn knowing(self, known: &'static [&'static str]) -> Self {
        Self {
            known: Some(known),
            ..self
        }
    }
}

macro_rules! plain {
    ($($name:ident)*) => {
        $(fn $name<V: Visitor<'de>>(self, v: V) -> Result<V::Value, Bad> {
            self.deserialize_any(v)
        })*
    };
}
impl<'de> Deserializer<'de> for Reader<'_> {
    type Error = Bad;
    fn deserialize_any<V: Visitor<'de>>(self, v: V) -> Result<V::Value, Bad> {
        match self.value {
            Value::Null => v.visit_unit(),
            Value::Bool(x) => v.visit_bool(x),
            Value::String(x) => v.visit_string(x),
            Value::Number(n) => match (n.as_u64(), n.as_i64()) {
                (Some(x), _) => v.visit_u64(x),
                (_, Some(x)) => v.visit_i64(x),
                _ => v.visit_f64(n.as_f64().unwrap_or(0.)),
            },
            Value::Array(list) => v.visit_seq(List {
                list: list.into_iter(),
                lost: self.lost,
            }),
            Value::Object(map) => v.visit_map(Fields {
                map: map.into_iter(),
                next: None,
                lost: self.lost,
                known: self.known,
            }),
        }
    }
    fn deserialize_option<V: Visitor<'de>>(self, v: V) -> Result<V::Value, Bad> {
        match self.value {
            Value::Null => v.visit_none(),
            _ => v.visit_some(self),
        }
    }
    fn deserialize_newtype_struct<V: Visitor<'de>>(
        self,
        _: &'static str,
        v: V,
    ) -> Result<V::Value, Bad> {
        v.visit_newtype_struct(self)
    }
    fn deserialize_struct<V: Visitor<'de>>(
        self,
        _: &'static str,
        fields: &'static [&'static str],
        v: V,
    ) -> Result<V::Value, Bad> {
        self.knowing(fields).deserialize_any(v)
    }
    fn deserialize_enum<V: Visitor<'de>>(
        self,
        _: &'static str,
        _: &'static [&'static str],
        v: V,
    ) -> Result<V::Value, Bad> {
        let (name, value) = match self.value {
            Value::String(name) => (name, None),
            Value::Object(map) if map.len() == 1 => {
                let (name, value) = map.into_iter().next().unwrap_or_default();
                (name, Some(value))
            }
            _ => return Err(Bad::custom("expected the name of a kind")),
        };
        v.visit_enum(Named {
            name,
            value,
            lost: self.lost,
        })
    }
    fn deserialize_unit_struct<V: Visitor<'de>>(
        self,
        _: &'static str,
        v: V,
    ) -> Result<V::Value, Bad> {
        self.deserialize_any(v)
    }
    fn deserialize_tuple_struct<V: Visitor<'de>>(
        self,
        _: &'static str,
        _: usize,
        v: V,
    ) -> Result<V::Value, Bad> {
        self.deserialize_any(v)
    }
    fn deserialize_tuple<V: Visitor<'de>>(self, _: usize, v: V) -> Result<V::Value, Bad> {
        self.deserialize_any(v)
    }
    plain!(deserialize_bool deserialize_i8 deserialize_i16 deserialize_i32 deserialize_i64
        deserialize_u8 deserialize_u16 deserialize_u32 deserialize_u64 deserialize_f32
        deserialize_f64 deserialize_char deserialize_str deserialize_string deserialize_bytes
        deserialize_byte_buf deserialize_unit deserialize_seq deserialize_map
        deserialize_identifier deserialize_ignored_any);
}

struct List<'a> {
    list: std::vec::IntoIter<Value>,
    lost: &'a RefCell<Vec<String>>,
}
impl<'de> SeqAccess<'de> for List<'_> {
    type Error = Bad;
    fn next_element_seed<T: DeserializeSeed<'de>>(
        &mut self,
        seed: T,
    ) -> Result<Option<T::Value>, Bad> {
        let next = self.list.next();
        next.map(|x| seed.deserialize(Reader::of(x, self.lost)))
            .transpose()
    }
    fn size_hint(&self) -> Option<usize> {
        Some(self.list.len())
    }
}
struct Fields<'a> {
    map: <Map<String, Value> as IntoIterator>::IntoIter,
    next: Option<Value>,
    lost: &'a RefCell<Vec<String>>,
    known: Option<&'static [&'static str]>,
}
impl<'de> MapAccess<'de> for Fields<'_> {
    type Error = Bad;
    fn next_key_seed<K: DeserializeSeed<'de>>(&mut self, seed: K) -> Result<Option<K::Value>, Bad> {
        for (name, value) in self.map.by_ref() {
            if self.known.is_some_and(|k| !k.contains(&name.as_str())) {
                self.lost.borrow_mut().push(name);
                continue;
            }
            self.next = Some(value);
            let name: StringDeserializer<Bad> = name.into_deserializer();
            return seed.deserialize(name).map(Some);
        }
        Ok(None)
    }
    fn next_value_seed<V: DeserializeSeed<'de>>(&mut self, seed: V) -> Result<V::Value, Bad> {
        let value = self.next.take().unwrap_or_default();
        seed.deserialize(Reader::of(value, self.lost))
    }
}
struct Named<'a> {
    name: String,
    value: Option<Value>,
    lost: &'a RefCell<Vec<String>>,
}
impl<'de, 'a> EnumAccess<'de> for Named<'a> {
    type Error = Bad;
    type Variant = Reader<'a>;
    fn variant_seed<V: DeserializeSeed<'de>>(self, seed: V) -> Result<(V::Value, Reader<'a>), Bad> {
        let name: StringDeserializer<Bad> = self.name.into_deserializer();
        let what = seed.deserialize(name)?;
        Ok((what, Reader::of(self.value.unwrap_or_default(), self.lost)))
    }
}
impl<'de> VariantAccess<'de> for Reader<'_> {
    type Error = Bad;
    fn unit_variant(self) -> Result<(), Bad> {
        Ok(())
    }
    fn newtype_variant_seed<T: DeserializeSeed<'de>>(self, seed: T) -> Result<T::Value, Bad> {
        seed.deserialize(self)
    }
    fn tuple_variant<V: Visitor<'de>>(self, _: usize, v: V) -> Result<V::Value, Bad> {
        self.deserialize_any(v)
    }
    fn struct_variant<V: Visitor<'de>>(
        self,
        fields: &'static [&'static str],
        v: V,
    ) -> Result<V::Value, Bad> {
        self.knowing(fields).deserialize_any(v)
    }
}
