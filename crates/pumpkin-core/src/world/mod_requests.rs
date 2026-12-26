//! Changes that mods ask for. They are carried out together at one point in the tick.
use super::World;
use crate::entity::{EntityBase, r#type::from_type};
use pumpkin_data::{BlockStateId, damage::DamageType, entity::EntityType};
use pumpkin_util::math::{position::BlockPos, vector3::Vector3};
use pumpkin_world::world::BlockFlags;
use std::sync::{Arc, Mutex, PoisonError};
use tracing::warn;
use uuid::Uuid;

/// How many requests a world takes in one tick.
const MAX_QUEUED: usize = 4096;

#[derive(Clone, Debug)]
pub enum ModRequest {
    Damage {
        target: Uuid,
        amount: f32,
        kind: DamageType,
        attacker: Option<Uuid>,
    },
    Spawn {
        kind: &'static EntityType,
        position: Vector3<f64>,
    },
    Teleport {
        target: Uuid,
        position: Vector3<f64>,
        yaw: Option<f32>,
        pitch: Option<f32>,
    },
    SetBlock {
        position: BlockPos,
        state: BlockStateId,
    },
}

/// Why requests were not carried out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RequestRefusal {
    /// The world has too many requests this tick.
    Full,
    /// The entity is not in this world.
    NoEntity,
    /// The place is not loaded, or outside of the world.
    NoPlace,
    /// The amount or an angle is not a usable number.
    BadNumber,
}

type Answer = Box<dyn FnOnce(Result<(), RequestRefusal>) + Send>;

struct Group {
    owner: String,
    requests: Vec<ModRequest>,
    answer: Answer,
}

#[derive(Default)]
pub(super) struct ModRequests(Mutex<Vec<Group>>);

/// A request that passed its checks.
enum Checked {
    Damage {
        target: Arc<dyn EntityBase>,
        amount: f32,
        kind: DamageType,
        attacker: Option<Arc<dyn EntityBase>>,
    },
    Spawn {
        kind: &'static EntityType,
        position: Vector3<f64>,
    },
    Teleport {
        target: Arc<dyn EntityBase>,
        position: Vector3<f64>,
        yaw: Option<f32>,
        pitch: Option<f32>,
    },
    SetBlock {
        position: BlockPos,
        state: BlockStateId,
    },
}

impl World {
    /// Queues changes of the mod `owner` for the next point in the tick where they are carried
    /// out. If one of them is refused, none happens. `answer` is told which it was.
    ///
    /// Plugins can still cancel a single change through its event.
    pub fn queue_mod_requests(
        &self,
        owner: String,
        requests: Vec<ModRequest>,
        answer: impl FnOnce(Result<(), RequestRefusal>) + Send + 'static,
    ) {
        let mut groups = self
            .mod_requests
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let queued: usize = groups.iter().map(|group| group.requests.len()).sum();
        if queued + requests.len() > MAX_QUEUED {
            drop(groups);
            answer(Err(RequestRefusal::Full));
            return;
        }
        groups.push(Group {
            owner,
            requests,
            answer: Box::new(answer),
        });
    }

    /// Carries out what is queued. Requests made meanwhile wait for the next tick.
    pub(super) fn run_mod_requests(self: &Arc<Self>) {
        let groups = std::mem::take(
            &mut *self
                .mod_requests
                .0
                .lock()
                .unwrap_or_else(PoisonError::into_inner),
        );
        for group in groups {
            let checked = group
                .requests
                .into_iter()
                .map(|request| self.check_mod_request(request))
                .collect::<Result<Vec<_>, _>>();
            match checked {
                Ok(checked) => {
                    for request in checked {
                        self.run_mod_request(request);
                    }
                    (group.answer)(Ok(()));
                }
                Err(refusal) => {
                    warn!("Refused the requests of mod {}: {refusal:?}", group.owner);
                    (group.answer)(Err(refusal));
                }
            }
        }
    }

    fn check_mod_request(&self, request: ModRequest) -> Result<Checked, RequestRefusal> {
        let entity = |id| {
            self.get_entity_by_uuid(id)
                .filter(|entity| !entity.get_entity().is_removed())
                .ok_or(RequestRefusal::NoEntity)
        };
        let loaded = |position: Vector3<f64>| {
            let finite = [position.x, position.y, position.z]
                .into_iter()
                .all(f64::is_finite);
            let block = BlockPos::floored_v(position);
            (finite && Self::is_valid(block) && self.is_loaded(&block))
                .then_some(position)
                .ok_or(RequestRefusal::NoPlace)
        };
        Ok(match request {
            ModRequest::Damage {
                target,
                amount,
                kind,
                attacker,
            } => {
                if !amount.is_finite() || amount < 0.0 {
                    return Err(RequestRefusal::BadNumber);
                }
                Checked::Damage {
                    target: entity(target)?,
                    amount,
                    kind,
                    attacker: attacker.map(entity).transpose()?,
                }
            }
            ModRequest::Spawn { kind, position } => Checked::Spawn {
                kind,
                position: loaded(position)?,
            },
            ModRequest::Teleport {
                target,
                position,
                yaw,
                pitch,
            } => {
                if [yaw, pitch].into_iter().flatten().any(|a| !a.is_finite()) {
                    return Err(RequestRefusal::BadNumber);
                }
                Checked::Teleport {
                    target: entity(target)?,
                    position: loaded(position)?,
                    yaw,
                    pitch,
                }
            }
            ModRequest::SetBlock { position, state } => {
                if !self.is_in_build_limit(position) || !self.is_loaded(&position) {
                    return Err(RequestRefusal::NoPlace);
                }
                Checked::SetBlock { position, state }
            }
        })
    }

    fn run_mod_request(self: &Arc<Self>, request: Checked) {
        match request {
            Checked::Damage {
                target,
                amount,
                kind,
                attacker,
            } => {
                let attacker = attacker.as_deref();
                target.damage_with_context(target.as_ref(), amount, kind, None, attacker, attacker);
            }
            Checked::Spawn { kind, position } => {
                self.spawn_entity(from_type(kind, position, self, Uuid::new_v4()));
            }
            Checked::Teleport {
                target,
                position,
                yaw,
                pitch,
            } => target.teleport(position, yaw, pitch, self.clone()),
            Checked::SetBlock { position, state } => {
                self.set_block_state(&position, state, BlockFlags::NOTIFY_ALL);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{ModRequest, RequestRefusal};
    use crate::test_support::TestWorld;
    use pumpkin_data::{Block, damage::DamageType};
    use pumpkin_util::math::position::BlockPos;
    use pumpkin_world::chunk::ChunkData;
    use std::sync::mpsc::channel;
    use uuid::Uuid;

    #[tokio::test]
    async fn a_refused_request_leaves_nothing_half_done() -> Result<(), Box<dyn std::error::Error>>
    {
        let world = TestWorld::new();
        let chunk = ChunkData::empty_sync(0, 0);
        world
            .level
            .loaded_chunks
            .insert(BlockPos::ZERO.chunk_position(), chunk);
        let position = BlockPos::new(1, 64, 1);
        let stone = ModRequest::SetBlock {
            position,
            state: Block::STONE.default_state.id,
        };
        let nobody = ModRequest::Damage {
            target: Uuid::new_v4(),
            amount: 1.0,
            kind: DamageType::GENERIC,
            attacker: None,
        };
        let (send, answers) = channel();
        for requests in [vec![stone.clone(), nobody], vec![stone]] {
            let send = send.clone();
            world.queue_mod_requests("kit".to_owned(), requests, move |answer| {
                let _ = send.send(answer);
            });
            assert_eq!(world.get_block(&position), &Block::AIR);
            world.run_mod_requests();
        }

        assert_eq!(answers.recv()?, Err(RequestRefusal::NoEntity));
        assert_eq!(answers.recv()?, Ok(()));
        assert_eq!(world.get_block(&position), &Block::STONE);
        Ok(())
    }
}
