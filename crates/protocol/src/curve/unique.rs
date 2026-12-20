use serde::{
    Deserialize, Deserializer,
    de::{Error, MapAccess, SeqAccess, Visitor},
};
use serde_json::{Map, Value};
use std::fmt;

pub struct UniqueValue(pub Value);

impl<'de> Deserialize<'de> for UniqueValue {
    fn deserialize<D: Deserializer<'de>>(input: D) -> Result<Self, D::Error> {
        input.deserialize_any(UniqueVisitor)
    }
}

struct UniqueVisitor;

impl<'de> Visitor<'de> for UniqueVisitor {
    type Value = UniqueValue;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("JSON with distinct object keys")
    }

    fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<UniqueValue, M::Error> {
        let mut object = Map::new();
        while let Some(key) = map.next_key::<String>()? {
            if object.contains_key(&key) {
                return Err(M::Error::custom("duplicate JSON key"));
            }
            object.insert(key, map.next_value::<UniqueValue>()?.0);
        }
        Ok(UniqueValue(Value::Object(object)))
    }

    fn visit_seq<S: SeqAccess<'de>>(self, mut seq: S) -> Result<UniqueValue, S::Error> {
        let mut items = Vec::new();
        while let Some(UniqueValue(item)) = seq.next_element()? {
            items.push(item);
        }
        Ok(UniqueValue(Value::Array(items)))
    }

    fn visit_unit<E>(self) -> Result<UniqueValue, E> {
        Ok(UniqueValue(Value::Null))
    }

    fn visit_bool<E>(self, value: bool) -> Result<UniqueValue, E> {
        Ok(UniqueValue(value.into()))
    }

    fn visit_i64<E>(self, value: i64) -> Result<UniqueValue, E> {
        Ok(UniqueValue(value.into()))
    }

    fn visit_u64<E>(self, value: u64) -> Result<UniqueValue, E> {
        Ok(UniqueValue(value.into()))
    }

    fn visit_f64<E>(self, value: f64) -> Result<UniqueValue, E> {
        Ok(UniqueValue(value.into()))
    }

    fn visit_str<E>(self, value: &str) -> Result<UniqueValue, E> {
        Ok(UniqueValue(value.into()))
    }
}

#[test]
fn keys_are_compared_after_unescaping_and_only_in_their_own_object() {
    let valid =
        r#"[{"offset":-5,"name":"A"},{"offset":0,"name":null},true,55.5,18446744073709551615]"#;
    let parsed = serde_json::from_str::<UniqueValue>(valid).unwrap();
    assert_eq!(parsed.0, serde_json::from_str::<Value>(valid).unwrap());
    for invalid in [
        r#"{"writable":true,"writable":false}"#,
        r#"{"points":[{"reported":{"offset_\u006dhz":-99,"offset_mhz":60}}]}"#,
        r#"{"mem_clock_offsets":{"0":null,"0":0}}"#,
        r#"{"private":null,"private":null}"#,
    ] {
        let error = serde_json::from_str::<UniqueValue>(invalid).err().unwrap();
        assert!(error.to_string().starts_with("duplicate JSON key"));
        assert!(!error.to_string().contains("private"));
    }
}
