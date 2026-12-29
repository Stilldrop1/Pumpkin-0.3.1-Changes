use pumpkin_data::dimension::Dimension;
use pumpkin_protocol::{bedrock::client::set_time::CSetTime, java::client::play::CUpdateTime};
use std::{sync::atomic::Ordering::Relaxed, time::Duration};

use pumpkin_world::world_info::LevelData;
use std::collections::BTreeMap;
use std::sync::{PoisonError, RwLock};

use crate::server::Server;
use crate::world::World;

#[derive(Clone, Debug, PartialEq)]
pub struct ClockInstance {
    pub total_ticks: i64,
    pub partial_tick: f32,
    pub rate: f32,
    pub paused: bool,
}

impl Default for ClockInstance {
    fn default() -> Self {
        Self::new()
    }
}

impl ClockInstance {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            total_ticks: 0,
            partial_tick: 0.0,
            rate: 1.0,
            paused: false,
        }
    }

    pub const fn load_from(
        &mut self,
        total_ticks: i64,
        partial_tick: f32,
        rate: f32,
        paused: bool,
    ) {
        self.total_ticks = total_ticks;
        self.partial_tick = partial_tick;
        self.rate = rate;
        self.paused = paused;
    }

    pub fn tick(&mut self) {
        if !self.paused {
            self.partial_tick += self.rate;
            let full_ticks = self.partial_tick.floor() as i32;
            self.partial_tick -= full_ticks as f32;
            self.total_ticks += full_ticks as i64;
        }
    }

    pub const fn set_total_ticks(&mut self, total_ticks: i64) {
        self.total_ticks = total_ticks;
        self.partial_tick = 0.0;
    }

    pub fn add_ticks(&mut self, ticks: i64) {
        self.total_ticks = (self.total_ticks + ticks).max(0);
    }

    pub const fn set_paused(&mut self, paused: bool) {
        self.paused = paused;
    }

    pub const fn set_rate(&mut self, rate: f32) {
        self.rate = rate;
    }

    #[must_use]
    pub const fn pack_network_state(&self, advance_time: bool) -> (i64, f32, f32) {
        let paused = self.paused || !advance_time;
        let rate = if paused { 0.0 } else { self.rate };
        (self.total_ticks, self.partial_tick, rate)
    }
}

/// What the clock of a dimension does not listen to. Data packs say it with
/// `pumpkin:clock` in the file of the dimension.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ClockRules {
    /// It goes on when the rule `advance_time` is off.
    pub ignores_time_rule: bool,
    /// It goes on after `/time pause`.
    pub ignores_pause: bool,
}

/// Those of the dimensions of packs, by name.
static CLOCKS: RwLock<BTreeMap<String, ClockRules>> = RwLock::new(BTreeMap::new());

pub(crate) fn publish_clock(dimension: &str, rules: ClockRules) {
    let mut clocks = CLOCKS.write().unwrap_or_else(PoisonError::into_inner);
    clocks.insert(dimension.to_owned(), rules);
}

#[derive(Clone, Debug)]
pub struct LevelTime {
    pub rules: ClockRules,
    pub time_of_day: i64,
    pub world_age: i64,
    pub partial_tick: f32,
    pub rate: f32,
    pub paused: bool,
}

impl Default for LevelTime {
    fn default() -> Self {
        Self::new()
    }
}

impl World {
    /// Takes the time of a tick into the average, in which about the last 100 count.
    pub fn add_tick_time(&self, time: Duration) {
        let now = u64::try_from(time.as_nanos()).unwrap_or(u64::MAX);
        let average = match self.tick_nanos.load(Relaxed) {
            0 => now,
            old => old - old / 100 + now / 100,
        };
        self.tick_nanos.store(average, Relaxed);
    }

    /// The milliseconds that a tick of this world takes.
    #[must_use]
    pub fn mspt(&self) -> f64 {
        self.tick_nanos.load(Relaxed) as f64 / 1_000_000.0
    }
}

impl LevelTime {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            rules: ClockRules {
                ignores_time_rule: false,
                ignores_pause: false,
            },
            time_of_day: 0,
            world_age: 0,
            partial_tick: 0.0,
            rate: 1.0,
            paused: false,
        }
    }

    #[must_use]
    pub fn for_dimension(dimension: &Dimension, level_data: &LevelData) -> Self {
        let mut level_time = Self::new();
        let time_of_day = if *dimension == Dimension::OVERWORLD {
            level_data.day_time
        } else {
            level_time.time_of_day
        };
        level_time.load_from(time_of_day, level_data.time);
        let clocks = CLOCKS.read().unwrap_or_else(PoisonError::into_inner);
        let rules = clocks.get(dimension.minecraft_name).copied();
        level_time.rules = rules.unwrap_or_default();
        if let Some(clock) = level_data.clocks.get(dimension.minecraft_name) {
            if *dimension != Dimension::OVERWORLD {
                level_time.time_of_day = clock.total_ticks;
            }
            level_time.partial_tick = clock.partial_tick;
            level_time.rate = clock.rate;
            level_time.paused = clock.paused;
        }
        level_time
    }

    pub const fn load_from(&mut self, time_of_day: i64, world_age: i64) {
        self.time_of_day = time_of_day;
        self.world_age = world_age;
    }

    /// Vanilla `ServerLevel.tickTime`. Callers that emit periodic `CUpdateTime`
    /// (`forceGameTimeSynchronization`) must do so before this increment.
    pub fn tick(&mut self, advance_time: bool) {
        self.world_age = self.world_age.saturating_add(1);
        if self.runs(advance_time) {
            self.partial_tick += self.rate;
            let full_ticks = self.partial_tick.floor() as i32;
            self.partial_tick -= full_ticks as f32;
            self.time_of_day += full_ticks as i64;
        }
    }

    /// Whether the day goes on.
    #[must_use]
    pub const fn runs(&self, advance_time: bool) -> bool {
        (advance_time || self.rules.ignores_time_rule) && (!self.paused || self.rules.ignores_pause)
    }

    pub fn send_time(&self, world: &World) {
        let advance_time = {
            let lock = world.level_info.load();
            lock.game_rules.advance_time
        };

        let (total_ticks, partial_tick, rate) = self.pack_network_state(advance_time);

        world.broadcast_editioned(
            &CUpdateTime::new_clock(
                self.world_age,
                world.clock_id(),
                total_ticks,
                partial_tick,
                rate,
            ),
            &CSetTime::new(self.time_of_day as _), // TODO do we need to tell bedrock that time is frozen?
        );
    }

    /// Vanilla `ClientboundSetTimePacket(overworld.getGameTime(), Map.of())`.
    /// Clock entries would rewind `clockManager` and can freeze client
    /// `getGameTime()` across two piston animation ticks.
    ///
    /// Vanilla `PlayerList.broadcastAll`: every player, not only this world's.
    /// Per-player serialize is intentional; version grouping is world-scoped
    /// `broadcast_editioned`.
    /// `CUpdateTime.game_time` is global, Bedrock's `CSetTime` is a day time:
    /// the overworld's would snap a Nether or End client back to it. Runs before
    /// any world ticks, so every `time_of_day` read here is this tick's.
    // TODO: multiversion plugin: < 26.1 reads day time from this packet; fill it from the
    // client's last clock update instead of the empty list's day 0.
    pub fn send_game_time_sync(&self, server: &crate::server::Server) {
        let java = CUpdateTime {
            game_time: self.world_age,
            clock_updates: Vec::new(),
        };
        for world in server.worlds.load().iter() {
            let time_of_day = world.get_time_of_day();
            for player in world.players.load().iter() {
                let bedrock = CSetTime::new(player.client_time_of_day(time_of_day) as _);
                player.client.try_enqueue_packet_editioned(&java, &bedrock);
            }
        }
    }

    pub fn add_time(&mut self, time: i64) {
        self.time_of_day = (self.time_of_day + time).max(0);
    }

    pub const fn set_time(&mut self, time: i64) {
        self.time_of_day = time;
        self.partial_tick = 0.0;
    }

    pub const fn set_paused(&mut self, paused: bool) {
        self.paused = paused;
    }

    pub const fn set_rate(&mut self, rate: f32) {
        self.rate = rate;
    }

    #[must_use]
    pub const fn pack_network_state(&self, advance_time: bool) -> (i64, f32, f32) {
        let rate = if self.runs(advance_time) {
            self.rate
        } else {
            0.0
        };
        (self.time_of_day, self.partial_tick, rate)
    }

    #[must_use]
    pub const fn query_daytime(&self) -> i64 {
        self.time_of_day % 24000
    }

    #[must_use]
    pub const fn query_gametime(&self) -> i64 {
        self.world_age
    }

    #[must_use]
    pub const fn query_day(&self) -> i64 {
        self.time_of_day / 24000
    }

    #[must_use]
    pub const fn is_night(&self) -> bool {
        (self.time_of_day % 24000) >= 12000 && (self.time_of_day % 24000) <= 23999
    }
}

impl World {
    /// The place of the clock of this world in the registry of clocks.
    #[must_use]
    pub fn clock_id(&self) -> i32 {
        i32::from(self.dimension == Dimension::THE_END)
    }

    pub fn get_world_age(&self) -> i64 {
        self.level_time
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .world_age
    }

    /// Vanilla `MinecraftServer.forceGameTimeSynchronization`.
    ///
    /// Broadcasts current overworld `getGameTime()` with an empty clock map.
    /// Must run before [`crate::world::time::LevelTime::tick`]: the client
    /// already advanced to this number in `ClientLevel.tickTime()`. Sending the
    /// post-increment value, or a clock snapshot, makes `getGameTime()` hold
    /// for two client ticks, so `Entity.limitPistonMovement` does not reset
    /// `pistonDeltas` and clips the second honey/piston step at ±0.51.
    pub fn force_game_time_synchronization(&self, server: &Server) {
        let level_time = self
            .level_time
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        level_time.send_game_time_sync(server);
    }

    pub fn get_time_of_day(&self) -> i64 {
        self.level_time
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .time_of_day
    }

    /// Sets how fast the day goes and tells the players.
    pub fn set_clock_rate(&self, rate: f32) {
        let level_time = {
            let mut guard = self
                .level_time
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            guard.set_rate(rate);
            guard.clone()
        };
        level_time.send_time(self);
    }

    pub fn set_time_of_day(&self, time: i64) {
        let level_time = {
            let mut guard = self
                .level_time
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            guard.set_time(time);
            guard.clone()
        };
        level_time.send_time(self);
    }
}

struct CubicCurve {
    a: f32,
    b: f32,
    c: f32,
}

impl CubicCurve {
    fn new(v1: f32, v2: f32) -> Self {
        Self {
            a: 3.0 * v1 - 3.0 * v2 + 1.0,
            b: -6.0 * v1 + 3.0 * v2,
            c: 3.0 * v1,
        }
    }

    fn sample(&self, t: f32) -> f32 {
        ((self.a * t + self.b) * t + self.c) * t
    }

    fn sample_gradient(&self, t: f32) -> f32 {
        (3.0 * self.a * t + 2.0 * self.b) * t + self.c
    }
}

/// Calculates the celestial (sun) angle fraction in `[0.0, 1.0]`.
/// Matches vanilla 26.2 `EnvironmentAttributes.SUN_ANGLE` easing with `symmetricCubicBezier(0.362, 0.241)`.
#[must_use]
pub fn calculate_celestial_angle(time_of_day: i64) -> f32 {
    let ticks = time_of_day.rem_euclid(24000);
    let alpha = if ticks < 6000 {
        (ticks + 18000) as f32 / 24000.0
    } else {
        (ticks - 6000) as f32 / 24000.0
    };

    let x_curve = CubicCurve::new(0.362, 0.638);
    let y_curve = CubicCurve::new(0.241, 0.759);

    let mut t = alpha;
    let mut solved = false;
    for _ in 0..4 {
        let error = x_curve.sample(t) - alpha;
        if error.abs() < 1e-5 {
            solved = true;
            break;
        }
        let gradient = x_curve.sample_gradient(t);
        if gradient < 1e-5 {
            break;
        }
        t -= (error / gradient).clamp(-0.25, 0.25);
    }

    if !solved {
        let mut t0 = 0.0f32;
        let mut t1 = 1.0f32;
        for _ in 0..64 {
            if t0 >= t1 {
                break;
            }
            let error = x_curve.sample(t) - alpha;
            if error.abs() < 1e-5 {
                break;
            }
            if error < 0.0 {
                t0 = t;
            } else {
                t1 = t;
            }
            t = f32::midpoint(t1, t0);
        }
    }

    y_curve.sample(t)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::time::ClockInstance;

    #[test]
    fn clock_instance_ticking() {
        let mut clock = ClockInstance::new();
        assert_eq!(clock.total_ticks, 0);
        assert_eq!(clock.partial_tick, 0.0);
        assert_eq!(clock.rate, 1.0);
        assert!(!clock.paused);

        // Standard tick at rate 1.0
        clock.tick();
        assert_eq!(clock.total_ticks, 1);
        assert_eq!(clock.partial_tick, 0.0);

        // Half rate tick
        clock.set_rate(0.5);
        clock.tick();
        assert_eq!(clock.total_ticks, 1);
        assert_eq!(clock.partial_tick, 0.5);
        clock.tick();
        assert_eq!(clock.total_ticks, 2);
        assert_eq!(clock.partial_tick, 0.0);

        // Double rate tick
        clock.set_rate(2.0);
        clock.tick();
        assert_eq!(clock.total_ticks, 4);
        assert_eq!(clock.partial_tick, 0.0);

        // Paused clock
        clock.set_paused(true);
        clock.tick();
        assert_eq!(clock.total_ticks, 4);
    }

    #[tokio::test]
    async fn saved_game_time_survives_a_daylight_change() -> Result<(), Box<dyn std::error::Error>>
    {
        use pumpkin_world::world_info::{WorldInfoReader, anvil::AnvilLevelInfo};

        let folder = tempfile::tempdir()?;
        let server = crate::entity::ai::test_support::server(&folder).await?;
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let game_time = {
            let mut clock = world
                .level_time
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            clock.load_from(6000, 4_000_000_000);
            clock.tick(false);
            clock.set_time(18_000);
            clock.query_gametime()
        };
        server.save_world_info()?;
        let saved = AnvilLevelInfo.read_world_info(&server.basic_config.get_world_path())?;
        let overworld = LevelTime::for_dimension(&Dimension::OVERWORLD, &saved);
        let nether = LevelTime::for_dimension(&Dimension::THE_NETHER, &saved);
        assert_eq!(overworld.time_of_day, 18_000);
        assert_eq!(overworld.world_age, game_time);
        assert_eq!(nether.world_age, overworld.world_age);
        assert_eq!(nether.time_of_day, 0);
        server.shutdown().await;
        Ok(())
    }

    #[test]
    fn level_time_set_and_add() {
        let mut time = LevelTime::new();
        time.set_time(1000);
        assert_eq!(time.time_of_day, 1000);
        assert_eq!(time.partial_tick, 0.0);

        time.add_time(500);
        assert_eq!(time.time_of_day, 1500);

        time.add_time(-2000);
        assert_eq!(time.time_of_day, 0);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn send_world_info_sends_the_world_clock() -> Result<(), Box<dyn std::error::Error>> {
        use crate::entity::ai::test_support::{
            java_sound_recipient, server, wait_for_java_packets,
        };
        use pumpkin_data::{
            game_rules::{GameRule, GameRuleValue},
            packet::clientbound::play::SET_TIME,
        };
        use pumpkin_protocol::java::packet_decoder::TCPNetworkDecoder;

        let folder = tempfile::tempdir()?;
        let server = server(&folder).await?;
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        assert!(world.set_game_rule(&GameRule::AdvanceTime, GameRuleValue::Bool(false)));
        let (player, mut peer) = java_sound_recipient(&server, &world, "ClockTest")?;
        // Skip the join packets.
        wait_for_java_packets(&player, &mut peer).await?;

        world.send_world_info(&player);

        let mut decoder = TCPNetworkDecoder::new(&mut peer);
        let clock = tokio::time::timeout(std::time::Duration::from_secs(3), async {
            loop {
                let packet = decoder.get_raw_packet().await?;
                if packet.id == SET_TIME.0 {
                    return Ok::<_, Box<dyn std::error::Error>>(packet.payload);
                }
            }
        })
        .await??;
        // The clock rate is the last field: 0 while time is frozen.
        assert_eq!(clock[clock.len() - 4..], 0f32.to_be_bytes());
        server.shutdown().await;
        Ok(())
    }

    #[test]
    fn a_clock_can_ignore_the_rule_and_the_pause() {
        let goes_on = |rules, advance_time, paused| {
            let mut time = LevelTime::new();
            time.rules = rules;
            time.set_paused(paused);
            time.tick(advance_time);
            let told = time.pack_network_state(advance_time).2 > 0.0;
            assert_eq!(told, time.time_of_day == 1);
            told
        };
        let usual = ClockRules::default();
        let no_rule = ClockRules {
            ignores_time_rule: true,
            ..usual
        };
        let no_pause = ClockRules {
            ignores_pause: true,
            ..usual
        };
        for (rules, without_rule, while_paused) in [
            (usual, false, false),
            (no_rule, true, false),
            (no_pause, false, true),
        ] {
            assert!(goes_on(rules, true, false));
            assert_eq!(goes_on(rules, false, false), without_rule);
            assert_eq!(goes_on(rules, true, true), while_paused);
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn worlds_know_how_long_their_ticks_take() -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let server = crate::entity::ai::test_support::server(&folder).await?;
        let world = server.get_world_from_dimension(&Dimension::THE_NETHER);
        world.add_tick_time(Duration::from_millis(10));
        assert!((world.mspt() - 10.0).abs() < 0.01);
        world.add_tick_time(Duration::from_millis(110));
        assert!((world.mspt() - 11.0).abs() < 0.01);
        server.shutdown().await;
        Ok(())
    }
}

#[cfg(test)]
mod restart_tests {
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn the_speed_of_a_day_is_kept_after_a_restart() -> Result<(), Box<dyn std::error::Error>>
    {
        use crate::entity::ai::test_support::server;
        use pumpkin_data::dimension::Dimension;

        let folder = tempfile::tempdir()?;
        let first = server(&folder).await?;
        let world = first.get_world_from_dimension(&Dimension::OVERWORLD);
        let slow_down = |time: &mut super::LevelTime| {
            time.set_time(700);
            time.set_rate(0.5);
            time.set_paused(true);
        };
        slow_down(&mut *world.level_time.lock().map_err(|_| "lock")?);
        first.save_world_info()?;
        first.shutdown().await;

        let second = server(&folder).await?;
        let world = second.get_world_from_dimension(&Dimension::OVERWORLD);
        let time = world.level_time.lock().map_err(|_| "lock")?.clone();
        assert_eq!((time.time_of_day, time.paused), (700, true));
        assert!((time.rate - 0.5).abs() < 1e-6);
        second.shutdown().await;
        Ok(())
    }

    #[test]
    fn the_end_starts_with_its_own_clock() {
        use super::LevelTime;
        use pumpkin_data::dimension::Dimension;
        use pumpkin_world::world_info::{LevelData, data_files::DimensionClock};

        let mut data = LevelData::default(pumpkin_util::world_seed::Seed(1));
        data.day_time = 5;
        let clock = DimensionClock {
            total_ticks: 700,
            rate: 2.0,
            ..DimensionClock::default()
        };
        data.clocks.insert("minecraft:the_end".to_owned(), clock);
        let time = |dimension| LevelTime::for_dimension(&dimension, &data);
        let (end, overworld) = (time(Dimension::THE_END), time(Dimension::OVERWORLD));
        assert_eq!((end.time_of_day, overworld.time_of_day), (700, 5));
        assert!((end.rate - 2.0).abs() < 1e-6 && (overworld.rate - 1.0).abs() < 1e-6);
    }
}
