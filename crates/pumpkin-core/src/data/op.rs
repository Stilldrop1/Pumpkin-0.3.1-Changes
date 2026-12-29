use std::path::Path;

use pumpkin_config::op;
use serde::{Deserialize, Deserializer, Serialize};
use uuid::Uuid;

use super::{LoadJSONConfiguration, SaveJSONConfiguration};

#[derive(Serialize, Default)]
#[serde(transparent)]
pub struct OperatorConfig {
    pub ops: Vec<op::Op>,
}

/// A wrong entry is named in the log, and the others still count.
impl<'de> Deserialize<'de> for OperatorConfig {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let entries = Vec::<serde_json::Value>::deserialize(deserializer)?;
        let read = |entry: serde_json::Value| match op::Op::deserialize(&entry) {
            Ok(op) => Some(op),
            Err(error) => {
                tracing::error!("Ignoring the operator entry {entry}: {error}");
                None
            }
        };
        Ok(Self {
            ops: entries.into_iter().filter_map(read).collect(),
        })
    }
}

impl OperatorConfig {
    #[must_use]
    pub fn get_entry(&self, uuid: &Uuid) -> Option<&op::Op> {
        self.ops.iter().find(|entry| entry.uuid.eq(uuid))
    }
}

impl LoadJSONConfiguration for OperatorConfig {
    fn get_path() -> &'static Path {
        Path::new("ops.json")
    }
    fn validate(&self) {
        use std::collections::HashSet;

        let mut seen_uuids = HashSet::new();
        let mut seen_names = HashSet::new();

        for op in &self.ops {
            if op.uuid.is_nil() {
                tracing::warn!("Operator entry has nil UUID: {}", op.name);
            } else if !seen_uuids.insert(op.uuid) {
                tracing::warn!("Duplicate operator UUID: {}", op.uuid);
            }

            if op.name.trim().is_empty() {
                tracing::warn!("Operator entry has empty name: {}", op.uuid);
            } else if !seen_names.insert(op.name.to_lowercase()) {
                tracing::warn!("Duplicate operator name (case-insensitive): {}", op.name);
            }

            if op.level as u8 > 4 {
                tracing::warn!(
                    "Operator {} has invalid permission level: {}",
                    op.name,
                    op.level as u8
                );
            }
        }
    }
}

impl SaveJSONConfiguration for OperatorConfig {}

#[cfg(test)]
mod tests {
    use super::*;
    use pumpkin_util::PermissionLvl;

    const TEST_UUID: &str = "00000000-0000-0000-0000-000000000001";
    const SECOND_TEST_UUID: &str = "00000000-0000-0000-0000-000000000002";

    #[test]
    fn loads_vanilla_and_legacy_operator_entries() {
        for entry in [
            format!(
                r#"[{{"uuid":"{TEST_UUID}","name":"Operator","level":4,"bypassesPlayerLimit":true}}]"#
            ),
            format!(
                r#"[{{"uuid":"{TEST_UUID}","name":"Operator","level":4,"bypasses_player_limit":true}}]"#
            ),
        ] {
            let config: OperatorConfig = serde_json::from_str(&entry).unwrap();

            assert_eq!(config.ops.len(), 1);
            assert_eq!(config.ops[0].uuid, TEST_UUID.parse::<Uuid>().unwrap());
            assert_eq!(config.ops[0].level, PermissionLvl::Four);
            assert!(config.ops[0].bypasses_player_limit);
        }
    }

    #[test]
    fn defaults_missing_level_and_bypasses_player_limit() {
        let config: OperatorConfig = serde_json::from_str(&format!(
            r#"[
                {{"uuid":"{TEST_UUID}","name":"Operator","level":4}},
                {{"uuid":"{SECOND_TEST_UUID}","name":"Operator","bypassesPlayerLimit":true}}
            ]"#
        ))
        .unwrap();

        assert_eq!(config.ops.len(), 2);
        assert_eq!(config.ops[0].level, PermissionLvl::Four);
        assert!(!config.ops[0].bypasses_player_limit);
        assert_eq!(config.ops[1].level, PermissionLvl::Zero);
        assert!(config.ops[1].bypasses_player_limit);
    }

    #[test]
    fn a_wrong_entry_does_not_stop_the_others() {
        let config: OperatorConfig = serde_json::from_str(&format!(
            r#"[
                {{"uuid":"{TEST_UUID}","name":"First","level":4}},
                {{"uuid":"not a uuid","name":"Wrong","level":4}},
                {{"uuid":"{TEST_UUID}","name":"Too high","level":9}},
                {{"uuid":"{SECOND_TEST_UUID}","name":"Last","level":2}}
            ]"#
        ))
        .unwrap();
        let names: Vec<_> = config.ops.iter().map(|op| op.name.as_str()).collect();
        assert_eq!(names, ["First", "Last"]);
        assert!(serde_json::from_str::<OperatorConfig>("{").is_err());
    }
}
