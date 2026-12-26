// Copyright the iplore contributors
// SPDX-License-Identifier: MIT

use serde::de::value::{Error, MapDeserializer, SeqDeserializer};
use serde::de::{Deserializer, IntoDeserializer, Visitor};
use serde::{Serialize, Serializer, forward_to_deserialize_any};

pub enum Found<'a> {
    Text(&'a str),
    Whole(i64),
    Decimal(f64),
    Truth(bool),
    Flags(Vec<&'a str>),
    Group(Vec<(&'a str, Found<'a>)>),
}

impl Serialize for Found<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Found::Text(text) => serializer.serialize_str(text),
            Found::Whole(number) => serializer.serialize_i64(*number),
            Found::Decimal(number) => serializer.serialize_f64(*number),
            Found::Truth(truth) => serializer.serialize_bool(*truth),
            Found::Flags(names) => names.serialize(serializer),
            Found::Group(fields) => {
                serializer.collect_map(fields.iter().map(|(name, value)| (name, value)))
            }
        }
    }
}

impl<'de> IntoDeserializer<'de> for Found<'de> {
    type Deserializer = Self;

    fn into_deserializer(self) -> Self {
        self
    }
}

impl<'de> Deserializer<'de> for Found<'de> {
    type Error = Error;

    fn deserialize_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        match self {
            Found::Text(text) => visitor.visit_borrowed_str(text),
            Found::Whole(number) => visitor.visit_i64(number),
            Found::Decimal(number) => visitor.visit_f64(number),
            Found::Truth(truth) => visitor.visit_bool(truth),
            Found::Flags(names) => {
                visitor.visit_seq(SeqDeserializer::new(names.into_iter()))
            }
            Found::Group(fields) => {
                visitor.visit_map(MapDeserializer::new(fields.into_iter()))
            }
        }
    }

    fn deserialize_option<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        visitor.visit_some(self)
    }

    forward_to_deserialize_any! {
        bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string bytes
        byte_buf unit unit_struct newtype_struct seq tuple tuple_struct map struct enum
        identifier ignored_any
    }
}
