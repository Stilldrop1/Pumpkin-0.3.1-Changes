//! Changes that mods ask for. They are carried out together at one point in the tick.
use super::World;
use super::mod_animations::ModAnimation;
use super::mod_particles::ModParticles;
use super::mod_things::ModAction;
use crate::entity::living::INFINITE_DURATION;
use crate::entity::own_mobs::MobOrder;
use crate::entity::{EntityBase, player::Player, r#type::from_type};
use crate::net::DisconnectReason;
use crate::world::game_event::GameEventContext;
use bytes::Bytes;
use pumpkin_data::Advancement;
use pumpkin_data::data_component_impl::{IdOr, SoundEvent};
use pumpkin_data::effect::StatusEffect;
use pumpkin_data::game_event::GameEvent;
use pumpkin_data::potion::Effect;
use pumpkin_data::sound::SoundCategory;
use pumpkin_data::{BlockStateId, damage::DamageType, entity::EntityType};
use pumpkin_protocol::codec::data_component::data_to_proto_sound;
use pumpkin_protocol::java::client::play::{CCustomPayload, CSoundEffect};
use pumpkin_util::math::{position::BlockPos, vector3::Vector3};
use pumpkin_util::text::TextComponent;
use pumpkin_world::tick::TickPriority;
use pumpkin_world::world::BlockFlags;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::{Arc, Mutex, PoisonError};
use tracing::warn;
use uuid::Uuid;

/// How many requests a world takes in one tick.
const MAX_QUEUED: usize = 4096;

#[derive(Clone)]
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
    /// How fast the day goes. The usual speed is 1.
    ClockRate {
        rate: f32,
    },
    /// The entity does not tick for a time. With 0 it goes on. This is not for players.
    Freeze {
        target: Uuid,
        ticks: i32,
    },
    Teleport {
        target: Uuid,
        position: Vector3<f64>,
        yaw: Option<f32>,
        pitch: Option<f32>,
    },
    /// Sculk sensors and wardens can hear it. `source` is the entity that made it.
    GameEvent {
        event: GameEvent,
        position: Vector3<f64>,
        source: Option<Uuid>,
    },
    SetBlock {
        position: BlockPos,
        state: BlockStateId,
    },
    /// The block there gets a scheduled tick.
    BlockTick {
        position: BlockPos,
        delay: u8,
    },
    Heal {
        target: Uuid,
        amount: f32,
    },
    GiveEffect {
        target: Uuid,
        effect: Effect,
    },
    TakeEffect {
        target: Uuid,
        effect: &'static StatusEffect,
    },
    /// Whether a mob stays when no player is near.
    KeepMob {
        target: Uuid,
        stays: bool,
    },
    /// Adds to the movement of an entity.
    Push {
        target: Uuid,
        velocity: Vector3<f64>,
    },
    Sound {
        sound: IdOr<SoundEvent>,
        category: SoundCategory,
        position: Vector3<f64>,
        volume: f32,
        pitch: f32,
        /// The players that hear it. Everyone near it if this is empty.
        players: Vec<Uuid>,
    },
    /// Takes points away if the number is negative.
    Experience {
        player: Uuid,
        points: i32,
    },
    Levels {
        player: Uuid,
        levels: i32,
    },
    /// The name in the player list, or the usual one again.
    ListName {
        player: Uuid,
        name: Option<TextComponent>,
    },
    /// The texts above and below the player list, for one player.
    ListTexts {
        player: Uuid,
        header: TextComponent,
        footer: TextComponent,
    },
    /// For the half of the mod on the client.
    Message {
        player: Uuid,
        channel: String,
        data: Bytes,
    },
    Kick {
        player: Uuid,
        reason: TextComponent,
    },
    /// The items of a group can not be used for some ticks. Without a group of their own, the
    /// name of the item is the group.
    Cooldown {
        player: Uuid,
        group: String,
        ticks: i32,
    },
    /// The player respawns next to this block, as long as it is there and in the tag
    /// `pumpkin:respawn_places`.
    RespawnPlace {
        player: Uuid,
        position: BlockPos,
    },
    /// The player lies down on this block, which is a bed or in the tag `pumpkin:sleeping_places`.
    Sleep {
        player: Uuid,
        position: BlockPos,
    },
    /// Something happened that advancements can ask for, under a name of the mod.
    Trigger {
        player: Uuid,
        name: String,
        fields: serde_json::Value,
    },
    /// Meets a criterion of an advancement, or all of them.
    Advancement {
        player: Uuid,
        advancement: &'static Advancement,
        criterion: Option<String>,
    },
    Particles(ModParticles),
    Animation(ModAnimation),
    /// Lets a place shine, whatever its block does by itself.
    Light {
        position: BlockPos,
        light: u8,
    },
    Order {
        mob: Uuid,
        order: MobOrder,
    },
    Action(ModAction),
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
    /// There is no loot table or feature with this name.
    Unknown,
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
    BlockTick {
        position: BlockPos,
        delay: u8,
    },
    GameEvent(GameEvent, Vector3<f64>, Option<Arc<dyn EntityBase>>),
    Heal {
        target: Arc<dyn EntityBase>,
        amount: f32,
    },
    ClockRate(f32),
    Freeze(Arc<dyn EntityBase>, i32),
    GiveEffect(Arc<dyn EntityBase>, Effect),
    TakeEffect(Arc<dyn EntityBase>, &'static StatusEffect),
    KeepMob(Arc<dyn EntityBase>, bool),
    Push {
        target: Arc<dyn EntityBase>,
        velocity: Vector3<f64>,
    },
    Sound {
        sound: IdOr<SoundEvent>,
        category: SoundCategory,
        position: Vector3<f64>,
        volume: f32,
        pitch: f32,
        players: Vec<Arc<Player>>,
    },
    Player(Arc<Player>, PlayerChange),
    Particles(ModParticles),
    Animation(Arc<dyn EntityBase>, ModAnimation),
    Light(BlockPos, u8),
    Order(Arc<dyn EntityBase>, MobOrder),
    Action(ModAction),
}

enum PlayerChange {
    Experience(i32),
    Levels(i32),
    ListName(Option<TextComponent>),
    ListTexts(TextComponent, TextComponent),
    Kick(TextComponent),
    Cooldown(String, i32),
    RespawnPlace(BlockPos),
    Sleep(BlockPos),
    Trigger(String, serde_json::Value),
    Advancement(&'static Advancement, Option<String>),
    Message(String, Bytes),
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
    pub(crate) fn run_mod_requests(self: &Arc<Self>) {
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
                .iter()
                .map(|request| self.check_mod_request(&group.owner, request))
                .collect::<Result<Vec<_>, _>>();
            match checked {
                Ok(checked) => {
                    let server = self.server.upgrade();
                    for request in checked {
                        if let Some(server) = &server {
                            match &request {
                                Checked::SetBlock { position, .. } => {
                                    server.journal.block(self, *position);
                                }
                                Checked::Player(player, _) => server.journal.player(player),
                                Checked::Order(mob, _) => server.journal.entity(self, mob),
                                _ => {}
                            }
                        }
                        self.run_mod_request(&group.owner, request);
                    }
                    if let Some(server) = &server {
                        server.journal.keep_spawned(self);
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

    fn check_tagged(&self, position: &BlockPos, tag: &str) -> Result<(), RequestRefusal> {
        let there = self.is_in_build_limit(*position) && self.is_loaded(position);
        (there && self.has_live_tag(self.get_block(position), tag))
            .then_some(())
            .ok_or(RequestRefusal::NoPlace)
    }

    #[expect(clippy::too_many_lines, reason = "one arm for each kind of request")]
    fn check_mod_request(
        &self,
        owner: &str,
        request: &ModRequest,
    ) -> Result<Checked, RequestRefusal> {
        let entity = |id| {
            self.get_entity_by_uuid(id)
                .filter(|entity| !entity.get_entity().is_removed())
                .ok_or(RequestRefusal::NoEntity)
        };
        let player = |id| self.get_player_by_uuid(id).ok_or(RequestRefusal::NoEntity);
        let loaded = |position: Vector3<f64>| {
            let finite = [position.x, position.y, position.z]
                .into_iter()
                .all(f64::is_finite);
            let block = BlockPos::floored_v(position);
            (finite && Self::is_valid(block) && self.is_loaded(&block))
                .then_some(position)
                .ok_or(RequestRefusal::NoPlace)
        };
        Ok(match request.clone() {
            ModRequest::Action(action) => {
                self.check_mod_action(owner, &action)?;
                Checked::Action(action)
            }
            ModRequest::Light { position, light } => {
                if light > 15 {
                    return Err(RequestRefusal::BadNumber);
                }
                if !self.is_in_build_limit(position) || !self.is_loaded(&position) {
                    return Err(RequestRefusal::NoPlace);
                }
                Checked::Light(position, light)
            }
            ModRequest::Order { mob, order } => {
                let mob = entity(mob)?;
                if mob.get_mob().is_none() {
                    return Err(RequestRefusal::NoEntity);
                }
                if !order.is_possible() {
                    return Err(RequestRefusal::BadNumber);
                }
                if let MobOrder::Fight(Some(target)) = order {
                    entity(target)?;
                }
                Checked::Order(mob, order)
            }
            ModRequest::Particles(particles) => {
                particles.check(owner)?;
                loaded(particles.position)?;
                Checked::Particles(particles)
            }
            ModRequest::Animation(animation) => {
                animation.check(owner)?;
                Checked::Animation(entity(animation.entity)?, animation)
            }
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
            ModRequest::GameEvent {
                event,
                position,
                source,
            } => {
                let source = source.map(entity).transpose()?;
                Checked::GameEvent(event, loaded(position)?, source)
            }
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
            // The same limits as in the command.
            ModRequest::ClockRate { rate } => (1.0e-5..=1000.0)
                .contains(&rate)
                .then_some(Checked::ClockRate(rate))
                .ok_or(RequestRefusal::BadNumber)?,
            ModRequest::Freeze { target, ticks } => {
                let target = entity(target)?;
                if target.get_player().is_some() {
                    return Err(RequestRefusal::NoEntity);
                }
                Checked::Freeze(target, ticks.max(0))
            }
            ModRequest::SetBlock { position, state } => {
                if !self.is_in_build_limit(position) || !self.is_loaded(&position) {
                    return Err(RequestRefusal::NoPlace);
                }
                Checked::SetBlock { position, state }
            }
            ModRequest::BlockTick { position, delay } => {
                if !self.is_in_build_limit(position) || !self.is_loaded(&position) {
                    return Err(RequestRefusal::NoPlace);
                }
                Checked::BlockTick { position, delay }
            }
            ModRequest::Heal { target, amount } => {
                if !amount.is_finite() || amount < 0.0 {
                    return Err(RequestRefusal::BadNumber);
                }
                Checked::Heal {
                    target: entity(target)?,
                    amount,
                }
            }
            ModRequest::GiveEffect { target, ref effect } => {
                if effect.duration < 1 && effect.duration != INFINITE_DURATION {
                    return Err(RequestRefusal::BadNumber);
                }
                Checked::GiveEffect(entity(target)?, effect.clone())
            }
            ModRequest::TakeEffect { target, effect } => {
                Checked::TakeEffect(entity(target)?, effect)
            }
            ModRequest::KeepMob { target, stays } => Checked::KeepMob(entity(target)?, stays),
            ModRequest::Push { target, velocity } => {
                let parts = [velocity.x, velocity.y, velocity.z];
                if parts.iter().any(|part| !part.is_finite()) {
                    return Err(RequestRefusal::BadNumber);
                }
                Checked::Push {
                    target: entity(target)?,
                    velocity,
                }
            }
            ModRequest::Sound {
                sound,
                category,
                position,
                volume,
                pitch,
                players,
            } => {
                if !volume.is_finite() || !pitch.is_finite() {
                    return Err(RequestRefusal::BadNumber);
                }
                Checked::Sound {
                    sound,
                    category,
                    position: loaded(position)?,
                    volume,
                    pitch,
                    players: players.into_iter().map(player).collect::<Result<_, _>>()?,
                }
            }
            ModRequest::Experience { player: id, points } => {
                Checked::Player(player(id)?, PlayerChange::Experience(points))
            }
            ModRequest::Levels { player: id, levels } => {
                Checked::Player(player(id)?, PlayerChange::Levels(levels))
            }
            ModRequest::ListName { player: id, name } => {
                Checked::Player(player(id)?, PlayerChange::ListName(name))
            }
            ModRequest::ListTexts {
                player: id,
                header,
                footer,
            } => Checked::Player(player(id)?, PlayerChange::ListTexts(header, footer)),
            ModRequest::Message {
                player: id,
                channel,
                data,
            } => Checked::Player(player(id)?, PlayerChange::Message(channel, data)),
            ModRequest::Kick { player: id, reason } => {
                Checked::Player(player(id)?, PlayerChange::Kick(reason))
            }
            ModRequest::Cooldown { ticks, .. } if ticks < 0 => {
                return Err(RequestRefusal::BadNumber);
            }
            ModRequest::Cooldown {
                player: id,
                group,
                ticks,
            } => Checked::Player(player(id)?, PlayerChange::Cooldown(group, ticks)),
            ModRequest::RespawnPlace {
                player: id,
                position,
            } => {
                self.check_tagged(&position, "#pumpkin:respawn_places")?;
                Checked::Player(player(id)?, PlayerChange::RespawnPlace(position))
            }
            ModRequest::Sleep {
                player: id,
                position,
            } => {
                self.check_tagged(&position, "#pumpkin:sleeping_places")?;
                Checked::Player(player(id)?, PlayerChange::Sleep(position))
            }
            ModRequest::Trigger {
                player: id,
                name,
                fields,
            } => Checked::Player(player(id)?, PlayerChange::Trigger(name, fields)),
            ModRequest::Advancement {
                player: id,
                advancement,
                criterion,
            } => {
                let is_there = |name: &String| advancement.get_criterion(name).is_some();
                if !criterion.as_ref().is_none_or(is_there) {
                    return Err(RequestRefusal::Unknown);
                }
                let change = PlayerChange::Advancement(advancement, criterion);
                Checked::Player(player(id)?, change)
            }
        })
    }

    fn run_mod_request(self: &Arc<Self>, owner: &str, request: Checked) {
        match request {
            Checked::Action(action) => self.run_mod_action(owner, action),
            Checked::Light(position, light) => {
                if self.set_own_light(&position, light) {
                    self.level.light_engine.update_lighting_at(position);
                }
            }
            Checked::Order(mob, order) => order.run(mob.as_ref()),
            Checked::Particles(particles) => self.show_mod_particles(&particles),
            Checked::Animation(entity, played) => self.play_mod_animation(entity.as_ref(), &played),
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
            Checked::GameEvent(event, position, source) => {
                let context = GameEventContext::new(source.as_deref(), None);
                self.emit_game_event_with_context(event.name(), position, &context);
            }
            Checked::Teleport {
                target,
                position,
                yaw,
                pitch,
            } => target.teleport(position, yaw, pitch, self.clone()),
            Checked::ClockRate(rate) => self.set_clock_rate(rate),
            Checked::Freeze(target, ticks) => {
                target.get_entity().held_ticks.store(ticks, Relaxed);
            }
            Checked::SetBlock { position, state } => {
                self.set_block_state(&position, state, BlockFlags::NOTIFY_ALL);
            }
            Checked::BlockTick { position, delay } => {
                let block = self.get_block(&position);
                self.schedule_block_tick(block, position, delay, TickPriority::Normal);
            }
            Checked::Heal { target, amount } => {
                if let Some(player) = target.get_player() {
                    player.heal(amount);
                } else if let Some(living) = target.get_living_entity() {
                    living.heal(amount);
                }
            }
            Checked::GiveEffect(target, effect) => {
                if let Some(living) = target.get_living_entity() {
                    living.add_effect(effect);
                }
            }
            Checked::TakeEffect(target, effect) => {
                if let Some(living) = target.get_living_entity() {
                    living.remove_effect(effect);
                }
            }
            Checked::KeepMob(target, stays) => {
                if let Some(mob) = target.get_mob() {
                    let mob = mob.get_mob_entity();
                    mob.persistence_required.store(stays, Relaxed);
                }
            }
            Checked::Push { target, velocity } => {
                if let Some(player) = target.get_player() {
                    let now = player.living_entity.entity.velocity.load();
                    player.set_velocity(now + velocity);
                } else {
                    target.get_entity().add_velocity(velocity);
                }
            }
            Checked::Sound {
                sound,
                category,
                position,
                volume,
                pitch,
                players,
            } => {
                if players.is_empty() {
                    self.play_any_sound(&sound, category, &position, volume, pitch);
                }
                let sound = data_to_proto_sound(&sound);
                let seed = rand::random();
                let packet = CSoundEffect::new(sound, category, &position, volume, pitch, seed);
                for player in players {
                    player.try_send_client_packet(&packet);
                }
            }
            Checked::Player(player, change) => change.run(&player),
        }
    }
}

impl PlayerChange {
    fn run(self, player: &Arc<Player>) {
        match self {
            Self::Experience(points) => player.add_experience_points(points),
            Self::Levels(levels) => player.add_experience_levels(levels),
            Self::ListName(name) => player.set_tab_list_name(name),
            Self::ListTexts(header, footer) => player.set_tab_list_header_footer(&header, &footer),
            Self::Message(channel, data) => {
                player.try_send_client_packet(&CCustomPayload::new(&channel, &data));
            }
            Self::Cooldown(group, ticks) => player.start_cooldown(group, ticks),
            Self::Trigger(name, fields) => player.trigger_own_criterion(&name, &fields),
            Self::Advancement(advancement, criterion) => {
                for name in advancement.criteria {
                    if criterion.as_ref().is_none_or(|wanted| wanted == name) {
                        player.trigger_advancement_criterion(advancement, name);
                    }
                }
            }
            Self::RespawnPlace(position) => {
                let dimension = player.world().dimension.clone();
                let (yaw, pitch) = player.rotation();
                player.set_respawn_point(dimension, position, yaw, pitch, false);
            }
            Self::Sleep(position) => {
                if !player.is_sleeping() {
                    player.sleep(position);
                }
            }
            Self::Kick(reason) => player.kick(DisconnectReason::Kicked, &reason),
        }
    }
}

#[cfg(test)]
mod clock_tests {
    use super::*;
    use crate::test_support::TestWorld;

    #[tokio::test]
    async fn mods_change_the_speed_of_the_day() {
        let world = TestWorld::new();
        for (rate, expected) in [(0.5, 0.5), (-1.0, 0.5), (f32::NAN, 0.5), (3.0, 3.0)] {
            let request = ModRequest::ClockRate { rate };
            world.queue_mod_requests("kit".to_owned(), vec![request], drop);
            world.run_mod_requests();
            let now = world.level_time.lock().unwrap().rate;
            assert!((now - expected).abs() < 1e-6, "{rate}");
        }
    }
}

#[cfg(test)]
mod freeze_tests {
    use super::*;

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_frozen_entity_does_not_tick() -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let server = crate::entity::ai::test_support::server(&folder).await?;
        let world = server.get_world_from_dimension(&pumpkin_data::dimension::Dimension::OVERWORLD);
        let entity = crate::entity::r#type::from_type(
            &EntityType::COW,
            Vector3::new(0.0, 80.0, 0.0),
            &world,
            Uuid::new_v4(),
        );
        let base = entity.get_entity();
        base.held_ticks.store(2, Relaxed);
        for (left, ticks) in [(1, 0), (0, 0), (0, 1)] {
            crate::world::tick_entity(entity.as_ref(), &server);
            assert_eq!(base.held_ticks.load(Relaxed), left);
            assert_eq!(base.tick_count.load(Relaxed), ticks);
        }
        server.shutdown().await;
        Ok(())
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

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn mods_grant_advancements() -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let server = crate::entity::ai::test_support::server(&folder).await?;
        let world = server.get_world_from_dimension(&pumpkin_data::dimension::Dimension::OVERWORLD);
        let (player, _peer) =
            crate::entity::ai::test_support::java_sound_recipient(&server, &world, "earner")?;
        player.advancements.lock().map_err(|_| "lock")?.player = std::sync::Arc::downgrade(&player);
        let (send, answers) = channel();
        for criterion in ["nothing", "crafting_table"] {
            let request = ModRequest::Advancement {
                player: player.gameprofile.id,
                advancement: pumpkin_data::Advancement::STORY_ROOT,
                criterion: Some(criterion.to_owned()),
            };
            let send = send.clone();
            world.queue_mod_requests("kit".to_owned(), vec![request], move |answer| {
                let _ = send.send(answer);
            });
        }
        world.run_mod_requests();
        assert_eq!(answers.recv()?, Err(RequestRefusal::Unknown));
        assert_eq!(answers.recv()?, Ok(()));
        assert!(player.has_advancement(pumpkin_data::Advancement::STORY_ROOT));
        server.shutdown().await;
        Ok(())
    }
}

#[cfg(test)]
mod respawn_tests {
    use super::*;
    use crate::entity::ai::test_support::{java_sound_recipient, load_pack, server};
    use pumpkin_data::{Block, dimension::Dimension};
    use pumpkin_world::chunk::ChunkData;

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn players_sleep_and_respawn_at_tagged_blocks() -> Result<(), Box<dyn std::error::Error>>
    {
        let folder = tempfile::tempdir()?;
        let server = server(&folder).await?;
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let (player, _peer) = java_sound_recipient(&server, &world, "sleeper")?;
        let position = BlockPos::new(8, 80, 8);
        let chunk = ChunkData::empty_sync(0, 0);
        world
            .level
            .loaded_chunks
            .insert(position.chunk_position(), chunk);
        world.set_block_state(
            &position,
            Block::MOSS_BLOCK.default_state.id,
            BlockFlags::empty(),
        );
        let id = player.gameprofile.id;
        let run = || {
            let place = ModRequest::RespawnPlace {
                player: id,
                position,
            };
            let sleep = ModRequest::Sleep {
                player: id,
                position,
            };
            world.queue_mod_requests("kit".to_owned(), vec![place, sleep], drop);
            world.run_mod_requests();
            player.is_sleeping()
        };
        assert!(!run());
        let moss = serde_json::json!({"values": ["minecraft:moss_block"]});
        load_pack(
            &server,
            &[
                ("pumpkin/tags/block/respawn_places.json", moss.clone()),
                ("pumpkin/tags/block/sleeping_places.json", moss),
            ],
        )?;
        assert!(run());
        player.stop_sleep_in_bed(true, false);
        assert!(player.calculate_respawn_point(true).await.is_some());
        world.set_block_state(
            &position,
            Block::STONE.default_state.id,
            BlockFlags::empty(),
        );
        assert!(player.calculate_respawn_point(true).await.is_none());
        server.shutdown().await;
        Ok(())
    }
}
