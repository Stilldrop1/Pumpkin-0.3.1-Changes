//! Runs code of a mod for one of its own things. Only what the mod asked for is run.
use super::fields::{EventField, Input, Value};
use crate::block::registry::BlockActionResult;
use crate::entity::EntityBase;
use crate::entity::player::Player;
use crate::world::World;
use pumpkin_data::item_stack::ItemStack;
use pumpkin_data::mod_items;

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
        /// The reply can end with the stack that is there now.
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
        /// It came with a structure that is turned, and its data is there. More data: the
        /// rotation and the mirror, by the names of vanilla.
        Structure: "structure",
    }
}

hooks! {
    /// What an item can have code for. All data starts with the world, who has it and the stack.
    /// Every reply can end with the stack that is there now. Replies of clicks start with a [`Use`].
    ItemHook {
        /// A player clicks with it. More data: the hand.
        Use: "use",
        /// A player clicks a block, before the block does anything. More data: the hand, the place,
        /// the side and the place on the block.
        UseFirst: "use_first",
        /// The block did nothing. The data is the same as for `UseFirst`.
        UseOnBlock: "use_on_block",
        /// More data: the entity.
        UseOnEntity: "use_on_entity",
        /// It was thrown and hit something. More data: who threw it if someone did, the entity
        /// that it hit if it is one, and the place. The one who has it is the thrown entity. There
        /// is no reply.
        Landed: "landed",
        /// A player, a mob or an animal wears it, and not in a hand. This comes in every tick. More
        /// data: the slot, such as `chest`, `body` or `saddle`. The reply is only the stack.
        Worn: "worn",
        /// It is held in use. More data: how many ticks are left. There is no reply.
        UseTick: "use_tick",
        /// The player let go. There is no reply.
        Release: "release",
        /// It was used until the end, such as eaten. More data: what is left of the stack. The
        /// reply is only what is left.
        Finish: "finish",
        /// A player hits an entity with it. More data: the entity.
        Hit: "hit",
        /// More data: the hand.
        Swing: "swing",
        /// It lies on the ground. This is asked once a second. The reply is only the stack.
        Ground: "ground",
        /// It wore out. There is no reply.
        Broken: "broken",
        /// A player holds or wears it. This is asked every tick. The reply is only the stack.
        Carried: "carried",
        /// It wears because a player used it. More data: by how much. The reply is how much is left
        /// to wear, and can end with the stack.
        Wear: "wear",
        /// It lies on the ground, and something such as fire destroys it. The reply is a list of the
        /// stacks that stay.
        Destroyed: "destroyed",
    }
}

hooks! {
    /// What a status effect can have code for. All data starts with the world, who has it, how
    /// many ticks are left and the level, which starts at 0. There are no replies.
    EffectHook {
        /// It was added, not when another one of its kind took over.
        Start: "effect_start",
        Tick: "effect_tick",
        /// The last number is 0 if it was removed, 1 if it ran out and 2 if its owner died.
        End: "effect_end",
    }
}

hooks! {
    /// What a mob can have code for. All data starts with the world and the mob. Only `Use` has a
    /// reply.
    MobHook {
        /// It is new in the world, and was not loaded with it.
        Spawned: "mob_spawned",
        Tick: "mob_tick",
        /// More data: the kind of damage, who did it and how much health it lost.
        Hurt: "mob_hurt",
        /// More data: the kind of damage and who did it.
        Died: "mob_died",
        /// A player clicks it. More data: the player, the hand and the stack. The reply is a
        /// [`Use`], and it can end with the stack that is there now.
        Use: "mob_use",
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

    /// Like [`Self::read`], for replies that can end with the new stack.
    #[must_use]
    pub fn read_with_stack(reply: &[u8], stack: &mut ItemStack) -> Self {
        let Some((first, rest)) = reply.split_at_checked(1) else {
            return Self::Pass;
        };
        read_stack(rest, stack);
        Self::read(first)
    }

    /// Nothing means that the game goes on as usual.
    #[must_use]
    pub const fn result(self) -> Option<BlockActionResult> {
        match self {
            Self::Pass => None,
            Self::Done => Some(BlockActionResult::Success),
            Self::Refused => Some(BlockActionResult::Consume),
        }
    }
}

/// Runs the code of a worn item. Returns the stack that is there now.
pub(crate) fn tick_worn(holder: &dyn EntityBase, slot: &str, stack: &ItemStack) -> ItemStack {
    let slot = slot.to_owned();
    let reply = ask_item(ItemHook::Worn, holder, stack, |call| call.with(&slot));
    let mut now = stack.clone();
    read_stack(&reply.unwrap_or_default(), &mut now);
    now
}

fn read_stack(reply: &[u8], stack: &mut ItemStack) {
    let mut input = Input(reply);
    if !reply.is_empty()
        && let Some(new) = ItemStack::read(&mut input)
        && input.0.is_empty()
    {
        *stack = new;
    }
}

/// Runs code of a mod for its item. Nothing comes back if it has none for this.
#[must_use]
pub fn ask_item(
    hook: ItemHook,
    holder: &dyn EntityBase,
    stack: &ItemStack,
    more: impl FnOnce(Call) -> Call,
) -> Option<Vec<u8>> {
    let rules = mod_items::rules(stack.item)?;
    if rules.hooks & hook.bit() == 0 || stack.is_empty() {
        return None;
    }
    let entity = holder.get_entity();
    let world = entity.world.load_full();
    let call = Call::new(hook.name()).with(&*world);
    let call = more(call.with(&entity.entity_uuid).with(stack));
    call.run(&world, stack.item.registry_key)
}

/// Like [`ask_item`], when the reply can only be the stack that is there now.
pub fn change_item(hook: ItemHook, holder: &dyn EntityBase, stack: &mut ItemStack) {
    if let Some(reply) = ask_item(hook, holder, stack, |call| call) {
        read_stack(&reply, stack);
    }
}

/// Lets the mod of an item take some of its wear, such as from a charge. Returns what is left.
#[must_use]
pub fn wear_item(player: &Player, stack: &mut ItemStack, amount: i32) -> i32 {
    let reply = ask_item(ItemHook::Wear, player, stack, |call| call.with(&amount));
    let Some(reply) = reply else {
        return amount;
    };
    let mut input = Input(&reply);
    let Some(left) = <i32 as Value>::read(&mut input) else {
        return amount;
    };
    let item = stack.item;
    let mut new = stack.clone();
    read_stack(input.0, &mut new);
    // The rest of the wear is for this item, so it can not become another one here.
    if new.item == item && !new.is_empty() {
        *stack = new;
    }
    left.max(0)
}

/// What stays of an item that is destroyed on the ground, if its mod has a say in it.
#[must_use]
pub fn destroy_item(entity: &dyn EntityBase, stack: &ItemStack) -> Vec<ItemStack> {
    let reply = ask_item(ItemHook::Destroyed, entity, stack, |call| call);
    let stays = reply.and_then(|reply| <Vec<ItemStack> as Value>::read(&mut Input(&reply)));
    stays.unwrap_or_default()
}

/// Lets the mod of the used item change what is left of the stack.
pub fn finish_item(player: &Player, used: &ItemStack, left: &mut ItemStack) {
    if let Some(reply) = ask_item(ItemHook::Finish, player, used, |call| call.with(&*left)) {
        read_stack(&reply, left);
    }
}

/// What a mod is told. It starts with the name of the hook.
pub struct Call(Vec<u8>);

impl Call {
    #[must_use]
    pub fn new(hook: &str) -> Self {
        Self(Vec::new()).with(&hook.to_owned())
    }

    /// Without a hook, for events.
    #[must_use]
    pub const fn data_only() -> Self {
        Self(Vec::new())
    }

    #[must_use]
    pub fn with(mut self, field: &(impl EventField + ?Sized)) -> Self {
        field.write(&mut self.0);
        self
    }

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
    use super::{BlockHook, Use, Value};
    use crate::mods::tests::NO_NEEDS;
    use crate::mods::{Answer, ModPack, Mods, clients::ClientNeeds, commands::ModCommand};
    use crate::server::Server;
    use pumpkin_data::item::Item;
    use pumpkin_data::item_stack::ItemStack;
    use std::sync::Weak;

    type Code = dyn Fn(&str, &[u8]) -> Vec<u8> + Send + Sync;

    pub struct HookMods(pub Box<Code>);

    impl Mods for HookMods {
        fn data_packs(&self) -> Vec<ModPack> {
            Vec::new()
        }
        fn client_needs(&self) -> &ClientNeeds {
            &NO_NEEDS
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

        let mut stack = ItemStack::new(3, &Item::STICK);
        let mut reply = vec![1];
        assert_eq!(Use::read_with_stack(&reply, &mut stack), Use::Done);
        assert_eq!(stack.item_count, 3);
        Value::write(&ItemStack::new(2, &Item::STICK), &mut reply);
        assert_eq!(Use::read_with_stack(&reply, &mut stack), Use::Done);
        assert_eq!(stack.item_count, 2);
    }
}
