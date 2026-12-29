//! Where, and in what groups, packs let mobs spawn by themselves.
use crate::entity::mob::spawn::SpawnRuleLevel;
use crate::entity::player::advancement::predicate::{matches_any_tag_or_id, matches_id};
use crate::world::World;
use pumpkin_data::biome::Spawner;
use pumpkin_data::structures::StructureKeys;
use pumpkin_data::{
    data_maps,
    entity::{EntityType, MobCategory},
    tag::RegistryKey,
};
use pumpkin_util::math::position::BlockPos;
use rand::RngExt;
use serde_json::Value;

/// A value of the data map `pumpkin:spawn_rules` of entities. What is left out has no say.
#[derive(Default, serde::Deserialize)]
#[serde(default)]
struct PackRules {
    /// The smallest and the largest group.
    group: Option<[i32; 2]>,
    min_y: Option<i32>,
    max_y: Option<i32>,
    /// The most light from blocks.
    max_light: Option<u8>,
    needs_sky: bool,
    /// The block below: a name, a tag or a list of them.
    on: Option<Value>,
    dimensions: Vec<String>,
    /// Such as `full_moon`.
    moon_phases: Vec<String>,
    /// The mob has to be in a piece of one of these.
    structures: Vec<String>,
}

impl PackRules {
    fn of(kind: &EntityType) -> Option<Self> {
        let rules = data_maps::value(RegistryKey::EntityType, "pumpkin:spawn_rules", kind.id)?;
        serde_json::from_value(rules).ok()
    }

    fn allow(&self, world: &World, pos: &BlockPos) -> bool {
        let one_of = |names: &[String], actual: &str| {
            names.is_empty() || names.iter().any(|name| matches_id(name, actual))
        };
        self.min_y.is_none_or(|min| pos.0.y >= min)
            && self.max_y.is_none_or(|max| pos.0.y <= max)
            && one_of(&self.dimensions, world.dimension.minecraft_name)
            && (self.moon_phases.is_empty() || {
                let moon = world.environment_attributes().get_value_moon_phase(pos);
                one_of(&self.moon_phases, moon.name())
            })
            && self
                .max_light
                .is_none_or(|max| SpawnRuleLevel::get_block_light_level(world, pos) <= max)
            && (!self.needs_sky || SpawnRuleLevel::get_sky_light_level(world, pos) == 15)
            && self.on.as_ref().is_none_or(|on| {
                let below = world.get_block(&pos.down());
                matches_any_tag_or_id(RegistryKey::Block, on, below.name)
            })
            && (self.structures.is_empty() || self.is_in_structure(world, pos))
    }

    fn is_in_structure(&self, world: &World, pos: &BlockPos) -> bool {
        let names = self.structures.iter();
        let names = names.map(|name| name.strip_prefix("minecraft:").unwrap_or(name));
        let wanted: Vec<_> = names.filter_map(StructureKeys::from_name).collect();
        let generator = world.level.world_gen.load();
        generator.has_structure_piece_at(*pos, &wanted)
    }
}

/// Whether packs let this kind of mob spawn here.
#[must_use]
pub fn allow(world: &World, kind: &EntityType, pos: &BlockPos) -> bool {
    PackRules::of(kind).is_none_or(|rules| rules.allow(world, pos))
}

/// The group whose limit counts for this kind of mob.
///
/// The data map `pumpkin:spawn_group` of entities gives one of vanilla's, such as `creature`.
#[must_use]
pub fn group(kind: &EntityType) -> &'static MobCategory {
    let own = data_maps::value(RegistryKey::EntityType, "pumpkin:spawn_group", kind.id);
    let group = own.and_then(|name| {
        let name = name.as_str()?;
        Some(match name.strip_prefix("minecraft:").unwrap_or(name) {
            "monster" => &MobCategory::MONSTER,
            "creature" => &MobCategory::CREATURE,
            "ambient" => &MobCategory::AMBIENT,
            "axolotls" => &MobCategory::AXOLOTLS,
            "underground_water_creature" => &MobCategory::UNDERGROUND_WATER_CREATURE,
            "water_creature" => &MobCategory::WATER_CREATURE,
            "water_ambient" => &MobCategory::WATER_AMBIENT,
            "misc" => &MobCategory::MISC,
            _ => return None,
        })
    });
    group.unwrap_or(kind.category)
}

/// How many come at once.
pub fn group_size<R: rand::Rng + ?Sized>(kind: &EntityType, spawner: &Spawner, rng: &mut R) -> i32 {
    let own = PackRules::of(kind).and_then(|rules| rules.group);
    let [min, max] = own.map_or([spawner.min_count, spawner.max_count], |group| {
        group.map(|count| count.clamp(0, 64))
    });
    min + rng.random_range(0..=(max - min).max(0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn packs_choose_where_mobs_spawn() -> Result<(), Box<dyn std::error::Error>> {
        use crate::entity::ai::test_support::{load_pack, server};
        use pumpkin_data::dimension::Dimension;
        let folder = tempfile::tempdir()?;
        let server = server(&folder).await?;
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let values = serde_json::json!({ "values": {
            "cow": { "group": [7, 7], "min_y": 60, "dimensions": ["overworld"] },
            "bat": { "on": "#minecraft:logs" }, "pig": { "structures": ["village_plains"] },
            "sheep": { "dimensions": ["the_nether"] }
        } });
        load_pack(
            &server,
            &[("pumpkin/data_maps/entity_type/spawn_rules.json", values)],
        )?;
        let place = |y| BlockPos::new(0, y, 0);
        assert!(allow(&world, &EntityType::COW, &place(60)));
        assert!(!allow(&world, &EntityType::COW, &place(59)));
        assert!(!allow(&world, &EntityType::SHEEP, &place(60)));
        assert!(!allow(&world, &EntityType::BAT, &place(60)));
        assert!(!allow(&world, &EntityType::PIG, &place(60)));
        assert!(allow(&world, &EntityType::CHICKEN, &place(0)));
        let spawner = Spawner {
            r#type: "minecraft:cow",
            min_count: 1,
            max_count: 2,
            weight: 1,
        };
        assert_eq!(group_size(&EntityType::COW, &spawner, &mut rand::rng()), 7);
        assert!(group_size(&EntityType::CHICKEN, &spawner, &mut rand::rng()) <= 2);
        server.shutdown().await;
        Ok(())
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn packs_choose_the_limit_a_mob_counts_for() -> Result<(), Box<dyn std::error::Error>> {
        use crate::entity::ai::test_support::{load_pack, server};
        use pumpkin_data::dimension::Dimension;
        let folder = tempfile::tempdir()?;
        let server = server(&folder).await?;
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let values = serde_json::json!({ "values": { "polar_bear": "minecraft:monster", "wolf": "nothing" } });
        load_pack(
            &server,
            &[("pumpkin/data_maps/entity_type/spawn_group.json", values)],
        )?;
        assert!(world.server.upgrade().is_some());
        assert_eq!(group(&EntityType::POLAR_BEAR), &MobCategory::MONSTER);
        assert_eq!(group(&EntityType::WOLF), &MobCategory::CREATURE);
        assert_eq!(group(&EntityType::CREEPER), &MobCategory::MONSTER);
        server.shutdown().await;
        Ok(())
    }
}
