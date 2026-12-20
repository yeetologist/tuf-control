use serde::{
    Deserialize, Deserializer,
    de::{Error, MapAccess, Visitor},
};
use serde_json::{Value, json};
use std::{collections::BTreeSet, fmt};
use tuf_protocol::curve::UniqueValue;

type Entries = Vec<(String, Value)>;

fn ordered<'de, D: Deserializer<'de>>(input: D) -> Result<Entries, D::Error> {
    struct Profiles;
    impl<'de> Visitor<'de> for Profiles {
        type Value = Entries;

        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("an ordered LACT profile map")
        }

        fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<Entries, M::Error> {
            let mut entries = Vec::new();
            let mut seen = BTreeSet::new();
            while let Some(name) = map.next_key::<String>()? {
                if entries.len() >= 128
                    || name.is_empty()
                    || name.len() > 128
                    || name.chars().any(char::is_control)
                    || !seen.insert(name.clone())
                {
                    return Err(M::Error::custom("invalid or repeated LACT profile"));
                }
                entries.push((name, map.next_value::<UniqueValue>()?.0));
            }
            Ok(entries)
        }
    }
    input.deserialize_map(Profiles)
}

#[derive(Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(super) struct Metadata {
    #[serde(deserialize_with = "ordered")]
    profiles: Entries,
    #[serde(deserialize_with = "ordered")]
    profile_hooks: Entries,
    current_profile: Value,
    auto_switch: bool,
    #[serde(default)]
    watcher_state: (),
}

impl Metadata {
    pub(super) fn summary(&self) -> Option<Value> {
        let names = self
            .profiles
            .iter()
            .map(|(name, _)| name.as_str())
            .collect::<Vec<_>>();
        if names.len() != self.profile_hooks.len()
            || (!self.current_profile.is_null() && !names.contains(&self.current_profile.as_str()?))
        {
            return None;
        }
        let mut hooked = Vec::new();
        for (name, (key, hooks)) in names.iter().zip(&self.profile_hooks) {
            if *name != key {
                return None;
            }
            if !hooks.as_object()?.is_empty() {
                hooked.push(key);
            }
        }
        Some(
            json!({"names":names,"selected":self.current_profile,"auto_switch":self.auto_switch,"with_hooks":hooked}),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"{"profiles":{"Z":{"type":"process","filter":{"name":"private"}},"A":null},"profile_hooks":{"Z":{"activated":"private-command"},"A":{}},"current_profile":null,"auto_switch":true,"watcher_state":null}"#;

    #[test]
    fn priority_and_private_rule_changes_invalidate_a_read() -> serde_json::Result<()> {
        let original: Metadata = serde_json::from_str(SAMPLE)?;
        assert_eq!(
            original.summary(),
            Some(json!({"names":["Z","A"],"selected":null,"auto_switch":true,"with_hooks":["Z"]}))
        );
        let reversed = r#"{"profiles":{"A":null,"Z":{"type":"process","filter":{"name":"private"}}},"profile_hooks":{"A":{},"Z":{"activated":"private-command"}},"current_profile":null,"auto_switch":true,"watcher_state":null}"#.to_owned();
        for changed in [
            reversed,
            SAMPLE.replace("private-command", "other"),
            SAMPLE.replace("private\"", "other\""),
        ] {
            let after: Metadata = serde_json::from_str(&changed)?;
            assert!(after.summary().is_some() && original != after);
        }
        Ok(())
    }

    #[test]
    fn reject_duplicate_names_and_inconsistent_profile_metadata() {
        for invalid in [
            SAMPLE.replace(r#""A":"#, r#""Z":"#),
            SAMPLE.replace(r#""name":"#, r#""name":"other","name":"#),
            SAMPLE.replace(r#""activated":"#, r#""activated":null,"activated":"#),
            SAMPLE.replace(r#""watcher_state":null"#, r#""unexpected":true"#),
            SAMPLE.replace(r#""watcher_state":null"#, r#""watcher_state":{}"#),
            SAMPLE.replace(
                r#""current_profile":null"#,
                r#""current_profile":"missing""#,
            ),
            SAMPLE.replace(r#","A":{}"#, ""),
        ] {
            assert!(
                serde_json::from_str::<Metadata>(&invalid)
                    .ok()
                    .and_then(|x| x.summary())
                    .is_none()
            );
        }
    }
}
