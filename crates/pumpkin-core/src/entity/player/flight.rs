//! Flying and gliding because of an attribute.
use super::Player;
use pumpkin_data::mod_attributes::Own;
use std::sync::PoisonError;

impl Player {
    pub(super) fn has_own_attribute(&self, own: Own) -> bool {
        let attribute = own.get();
        attribute.is_some_and(|attribute| self.living_entity.get_attribute_value(attribute) > 0.0)
    }

    /// Lets the player fly for as long as the attribute says so.
    pub(super) fn tick_own_flight(&self) {
        let flies = self.has_own_attribute(Own::CreativeFlight);
        {
            let abilities = self.abilities.lock();
            let mut abilities = abilities.unwrap_or_else(PoisonError::into_inner);
            if flies && !abilities.allow_flying {
                abilities.allow_flying = true;
                abilities.flies_by_attribute = true;
            } else if !flies && abilities.flies_by_attribute {
                abilities.allow_flying = false;
                abilities.flying = false;
                abilities.flies_by_attribute = false;
            } else {
                return;
            }
        }
        self.send_abilities_update();
    }
}

#[cfg(test)]
mod tests {
    use super::{Own, Player};
    use crate::entity::NBTStorage;
    use crate::entity::ai::test_support::{java_sound_recipient, server};
    use pumpkin_data::dimension::Dimension;
    use pumpkin_data::mod_attributes;
    use pumpkin_nbt::compound::NbtCompound;
    use std::sync::atomic::Ordering;

    fn may_fly(player: &Player) -> bool {
        player.abilities.lock().unwrap().allow_flying
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn attributes_let_a_player_fly_and_glide() -> Result<(), Box<dyn std::error::Error>> {
        mod_attributes::publish(Own::declarations().collect()).map_err(|_| "refused")?;
        let folder = tempfile::tempdir()?;
        let server = server(&folder).await?;
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let (player, _peer) = java_sound_recipient(&server, &world, "flier")?;
        let entity = &player.living_entity.entity;
        entity.on_ground.store(false, Ordering::Relaxed);
        let set = |own: Own, amount| {
            let attribute = own.get().ok_or("no attribute")?;
            player.living_entity.set_attribute_base(attribute, amount);
            Ok::<_, &str>(())
        };
        player.set_allow_flight(false);
        assert!(!player.can_glide());
        set(Own::Gliding, 1.0)?;
        assert!(player.can_glide());

        player.tick_own_flight();
        assert!(!may_fly(&player));
        set(Own::CreativeFlight, 1.0)?;
        player.tick_own_flight();
        assert!(may_fly(&player));
        let mut saved = NbtCompound::new();
        player.abilities.lock().unwrap().write_nbt(&mut saved);
        let saved = saved.get_compound("abilities").ok_or("not saved")?;
        assert_eq!(saved.get_bool("mayfly"), Some(false));
        set(Own::CreativeFlight, 0.0)?;
        player.tick_own_flight();
        assert!(!may_fly(&player));

        // What a plugin allowed stays.
        player.set_allow_flight(true);
        set(Own::CreativeFlight, 1.0)?;
        player.tick_own_flight();
        set(Own::CreativeFlight, 0.0)?;
        player.tick_own_flight();
        assert!(may_fly(&player));
        server.shutdown().await;
        Ok(())
    }
}
