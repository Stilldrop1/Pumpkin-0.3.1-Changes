//! What is saved about a player, also while they are offline.

use pumpkin_nbt::compound::NbtCompound;
use pumpkin_util::GameMode;
use pumpkin_util::math::{position::BlockPos, vector3::Vector3};
use uuid::Uuid;

use crate::entity::NBTStorage;
use crate::entity::player::read_last_death_location;
use crate::server::Server;

#[derive(Debug, PartialEq)]
pub struct SavedRespawn {
    pub dimension: String,
    pub position: BlockPos,
    pub yaw: f32,
    pub pitch: f32,
    pub forced: bool,
}

pub struct SavedPlayer {
    pub name: Option<String>,
    pub online: bool,
    pub dimension: Option<String>,
    pub position: Option<Vector3<f64>>,
    pub yaw: f32,
    pub pitch: f32,
    pub game_mode: Option<GameMode>,
    pub respawn: Option<SavedRespawn>,
    pub last_death: Option<(String, BlockPos)>,
}

fn read_respawn(nbt: &NbtCompound) -> Option<SavedRespawn> {
    let Some(respawn) = nbt.get_compound("respawn") else {
        return Some(SavedRespawn {
            position: BlockPos::new(
                nbt.get_int("SpawnX")?,
                nbt.get_int("SpawnY")?,
                nbt.get_int("SpawnZ")?,
            ),
            dimension: nbt
                .get_string("SpawnDimension")
                .unwrap_or("minecraft:overworld")
                .to_owned(),
            yaw: 0.0,
            pitch: 0.0,
            forced: nbt.get_bool("SpawnForced").unwrap_or(false),
        });
    };
    let &[x, y, z] = respawn.get_int_array("pos")? else {
        return None;
    };
    Some(SavedRespawn {
        dimension: respawn
            .get_string("dimension")
            .unwrap_or("minecraft:overworld")
            .to_owned(),
        position: BlockPos::new(x, y, z),
        yaw: respawn
            .get_float("yaw")
            .or_else(|| respawn.get_float("angle"))
            .unwrap_or(0.0),
        pitch: respawn.get_float("pitch").unwrap_or(0.0),
        forced: respawn.get_bool("forced").unwrap_or(false),
    })
}

impl SavedPlayer {
    #[must_use]
    pub fn from_nbt(nbt: &NbtCompound) -> Self {
        let position = match nbt.get_list("Pos") {
            Some([x, y, z]) => x
                .extract_double()
                .zip(y.extract_double())
                .zip(z.extract_double())
                .map(|((x, y), z)| Vector3::new(x, y, z)),
            _ => None,
        };
        let (yaw, pitch) = match nbt.get_list("Rotation") {
            Some([yaw, pitch]) => (
                yaw.extract_float().unwrap_or(0.0),
                pitch.extract_float().unwrap_or(0.0),
            ),
            _ => (0.0, 0.0),
        };
        Self {
            name: None,
            online: false,
            dimension: nbt.get_string("Dimension").map(ToOwned::to_owned),
            position,
            yaw,
            pitch,
            game_mode: nbt
                .get_int("playerGameType")
                .or_else(|| nbt.get_byte("playerGameType").map(i32::from))
                .and_then(|mode| GameMode::try_from(mode).ok()),
            respawn: read_respawn(nbt),
            last_death: read_last_death_location(nbt),
        }
    }
}

impl Server {
    /// The data of a player as it is saved, or as it would be now for somebody online.
    #[must_use]
    pub fn saved_player_data(&self, id: Uuid) -> Option<NbtCompound> {
        if let Some(player) = self.get_player_by_uuid(id) {
            let mut nbt = NbtCompound::new();
            player.write_nbt(&mut nbt);
            return Some(nbt);
        }
        self.player_data_storage.load_data(&id).ok().flatten()
    }

    /// What is known about a player, online or not.
    #[must_use]
    pub fn saved_player(&self, id: Uuid) -> Option<SavedPlayer> {
        let mut saved = SavedPlayer::from_nbt(&self.saved_player_data(id)?);
        if let Some(player) = self.get_player_by_uuid(id) {
            saved.online = true;
            saved.name = Some(player.gameprofile.name.clone());
        } else {
            saved.name = self
                .data
                .user_cache
                .write()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .get_by_uuid(id)
                .map(|entry| entry.name);
        }
        Some(saved)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pumpkin_nbt::tag::NbtTag;

    #[test]
    fn position_and_spawn_point_are_read() {
        let mut nbt = NbtCompound::new();
        nbt.put_list(
            "Pos",
            vec![
                NbtTag::Double(1.5),
                NbtTag::Double(64.0),
                NbtTag::Double(-2.5),
            ],
        );
        nbt.put_int("playerGameType", 1);
        nbt.put_int("SpawnX", 7);
        nbt.put_int("SpawnY", 8);
        nbt.put_int("SpawnZ", 9);

        let saved = SavedPlayer::from_nbt(&nbt);
        assert_eq!(saved.position, Some(Vector3::new(1.5, 64.0, -2.5)));
        assert_eq!(saved.game_mode, Some(GameMode::Creative));
        assert_eq!(
            saved.respawn.map(|respawn| respawn.position),
            Some(BlockPos::new(7, 8, 9))
        );

        let mut respawn = NbtCompound::new();
        respawn.put_string("dimension", "minecraft:the_nether".to_owned());
        respawn.put("pos", NbtTag::IntArray(vec![1, 2, 3]));
        respawn.put_float("yaw", 90.0);
        nbt.put_compound("respawn", respawn);
        assert_eq!(
            SavedPlayer::from_nbt(&nbt).respawn,
            Some(SavedRespawn {
                dimension: "minecraft:the_nether".to_owned(),
                position: BlockPos::new(1, 2, 3),
                yaw: 90.0,
                pitch: 0.0,
                forced: false,
            })
        );
    }
}
