//! Runs code of a mod for one of its own things. Only what the mod asked for is run.
use super::fields::EventField;
use crate::world::World;

macro_rules! hooks {
    ($(#[$note:meta])* $kind:ident { $($(#[$doc:meta])* $hook:ident: $name:literal,)* }) => {
        $(#[$note])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum $kind {
            $($(#[$doc])* $hook,)*
        }

        impl $kind {
            const ALL: &[(Self, &str)] = &[$((Self::$hook, $name)),*];

            #[must_use]
            pub fn from_name(name: &str) -> Option<Self> {
                let found = Self::ALL.iter().find(|(_, own)| *own == name);
                found.map(|(hook, _)| *hook)
            }

            #[must_use]
            pub const fn name(self) -> &'static str {
                match self {
                    $(Self::$hook => $name,)*
                }
            }

            /// The place of this hook in a list of hooks.
            #[must_use]
            pub const fn bit(self) -> u32 {
                1 << self as u32
            }
        }
    };
}

hooks! {
    /// What a block can have code for. All data starts with the world, the place and the state.
    BlockHook {
        /// A player clicks it without using the item. More data: the player, the side and the
        /// place on the block. The reply is a [`Use`].
        Use: "use",
        /// A player clicks it with an item. The item comes after the data of `Use`.
        UseItem: "use_item",
        /// Chooses the state before it is placed. More data: the player and the clicked side.
        /// The reply is the state.
        Place: "place",
        /// It was placed. More data: the state that was there.
        Placed: "placed",
        /// Another block is there now.
        Removed: "removed",
        /// Something next to it changed. More data: that block.
        Neighbor: "neighbor",
        RandomTick: "random_tick",
        /// A tick that the mod planned.
        ScheduledTick: "scheduled_tick",
        /// A player starts to mine it. More data: the player.
        Attack: "attack",
        /// An entity is on top of it. More data: the entity.
        Step: "step",
        /// An entity is inside of it. More data: the entity.
        Touch: "touch",
        /// More data: the projectile and where it hit.
        Projectile: "projectile",
        /// An explosion takes it away.
        Explode: "explode",
    }
}

/// What a mod did with a click.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Use {
    /// The game goes on as usual.
    Pass,
    Done,
    /// Nothing else happens.
    Refused,
}

impl Use {
    #[must_use]
    pub const fn read(reply: &[u8]) -> Self {
        match reply {
            [1] => Self::Done,
            [2] => Self::Refused,
            _ => Self::Pass,
        }
    }
}

/// What a mod is told. It starts with the name of the hook.
pub struct Call(Vec<u8>);

impl Call {
    #[must_use]
    pub fn new(hook: &str) -> Self {
        Self(Vec::new()).with(&hook.to_owned())
    }

    #[must_use]
    pub fn with(mut self, field: &(impl EventField + ?Sized)) -> Self {
        field.write(&mut self.0);
        self
    }

    #[cfg(test)]
    #[must_use]
    pub fn data(&self) -> &[u8] {
        &self.0
    }

    /// Runs the code for the thing `name`. Nothing comes back if there are no mods or it failed.
    #[must_use]
    pub fn run(&self, world: &World, name: &str) -> Option<Vec<u8>> {
        let server = world.server.upgrade()?;
        server.mods.as_ref()?.run_hook(name, &self.0)
    }
}

/// Mods in tests that only have hooks.
#[cfg(test)]
pub mod tests {
    use super::{BlockHook, Use};
    use crate::mods::{Answer, ModPack, Mods, commands::ModCommand};
    use crate::server::Server;
    use std::sync::Weak;

    type Code = dyn Fn(&str, &[u8]) -> Vec<u8> + Send + Sync;

    pub struct HookMods(pub Box<Code>);

    impl Mods for HookMods {
        fn data_packs(&self) -> Vec<ModPack> {
            Vec::new()
        }
        fn connect(&self, _server: Weak<Server>) {}
        fn tick(&self, _time: i64) {}
        fn commands(&self) -> Vec<ModCommand> {
            Vec::new()
        }
        fn run_command(&self, _name: &str, _data: &[u8]) -> Option<Vec<u8>> {
            None
        }
        fn run_hook(&self, name: &str, data: &[u8]) -> Option<Vec<u8>> {
            Some((self.0)(name, data))
        }
        fn listens(&self, _event: &str) -> bool {
            false
        }
        fn notify(&self, _event: &str, _data: &[u8]) {}
        fn ask(&self, _: &str, data: Vec<u8>, _: &dyn Fn(&[u8]) -> bool) -> (Answer, Vec<u8>) {
            (Answer::Usual, data)
        }
    }

    #[test]
    fn hooks_have_their_own_bit_and_name() {
        assert_eq!(BlockHook::from_name("use"), Some(BlockHook::Use));
        assert_eq!(BlockHook::from_name("other"), None);
        let bits = BlockHook::ALL.iter().fold(0, |bits, (hook, name)| {
            assert_eq!(hook.name(), *name);
            bits | hook.bit()
        });
        assert_eq!(bits.count_ones() as usize, BlockHook::ALL.len());
        assert_eq!(Use::read(&[]), Use::Pass);
        assert_eq!(Use::read(&[2]), Use::Refused);
    }
}
