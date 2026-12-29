pub use pumpkin_data::statistic::{CustomStatistic, StatisticCategory};
use pumpkin_nbt::compound::NbtCompound;
use pumpkin_nbt::tag::NbtTag;
use rustc_hash::FxHashMap;
use std::collections::BTreeMap;

/// Where the statistics of mods are saved.
const MOD_NBT_KEY: &str = "pumpkin:stats";

#[derive(Default)]
pub struct Statistics {
    /// (Category ID, Statistic ID) -> Value
    pub stats: FxHashMap<(i32, i32), i32>,
    /// Statistics of mods by name, also of mods that are gone, so that they come back with them.
    pub mod_stats: BTreeMap<String, i32>,
}

impl Statistics {
    pub fn increment(&mut self, category: StatisticCategory, stat: i32, amount: i32) {
        let entry = self.stats.entry((category as i32, stat)).or_insert(0);
        *entry = entry.saturating_add(amount);
    }

    pub fn increment_custom(&mut self, stat: CustomStatistic, amount: i32) {
        self.increment(StatisticCategory::Custom, stat as i32, amount);
    }

    /// Changes a statistic that a mod declared. Returns the new value, or nothing if there is
    /// no such statistic.
    pub fn increment_mod(&mut self, name: &str, amount: i32) -> Option<i32> {
        crate::entity::mod_stats::declared().get(name)?;
        let value = self.mod_stats.entry(name.to_owned()).or_insert(0);
        *value = value.saturating_add(amount);
        Some(*value)
    }

    #[must_use]
    pub fn get_mod(&self, name: &str) -> i32 {
        self.mod_stats.get(name).copied().unwrap_or(0)
    }

    pub fn set(&mut self, category: StatisticCategory, stat: i32, value: i32) {
        self.stats.insert((category as i32, stat), value);
    }

    #[must_use]
    pub fn get(&self, category: StatisticCategory, stat: i32) -> i32 {
        *self.stats.get(&(category as i32, stat)).unwrap_or(&0)
    }

    pub fn write_nbt(&self, nbt: &mut NbtCompound) {
        let mut stats_compound = NbtCompound::new();
        for ((category, stat), value) in &self.stats {
            stats_compound.put_int(&format!("{category}:{stat}"), *value);
        }
        nbt.put_compound("Statistics", stats_compound);
        if !self.mod_stats.is_empty() {
            let mut values = NbtCompound::new();
            for (name, value) in &self.mod_stats {
                values.put_int(name, *value);
            }
            nbt.put_compound(MOD_NBT_KEY, values);
        }
    }

    pub fn read_nbt(&mut self, nbt: &NbtCompound) {
        if let Some(stats_compound) = nbt.get_compound("Statistics") {
            for (key, tag) in &stats_compound.child_tags {
                let parts: Vec<&str> = key.split(':').collect();
                if let (NbtTag::Int(value), [cat_str, stat_str]) = (tag, parts.as_slice())
                    && let (Ok(category), Ok(stat)) =
                        (cat_str.parse::<i32>(), stat_str.parse::<i32>())
                {
                    self.stats.insert((category, stat), *value);
                }
            }
        }
        if let Some(values) = nbt.get_compound(MOD_NBT_KEY) {
            for (name, tag) in &values.child_tags {
                if let NbtTag::Int(value) = tag {
                    self.mod_stats.insert(name.to_string(), *value);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Statistics;
    use crate::entity::mod_stats::{StatFormat, publish};
    use pumpkin_nbt::compound::NbtCompound;
    use std::collections::BTreeMap;

    #[test]
    fn statistics_of_a_mod_are_kept_when_it_is_gone() {
        publish(BTreeMap::from([(
            "kit:spins".to_owned(),
            StatFormat::Default,
        )]));
        let mut statistics = Statistics::default();
        assert_eq!(statistics.increment_mod("kit:spins", 2), Some(2));
        assert_eq!(statistics.increment_mod("kit:unknown", 1), None);

        publish(BTreeMap::new());
        let mut nbt = NbtCompound::new();
        statistics.write_nbt(&mut nbt);
        let mut loaded = Statistics::default();
        loaded.read_nbt(&nbt);
        assert_eq!(loaded.increment_mod("kit:spins", 1), None);
        assert_eq!(loaded.get_mod("kit:spins"), 2);
    }
}
