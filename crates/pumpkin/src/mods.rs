//! Loads the mods and connects them to the game.
use crate::mod_content::{publish, remember_old_world};
use crate::mod_item_changes;
use crate::mod_tasks::{self, Tasks};
use crate::mod_workers;
use pumpkin_config::ModsConfig;
use pumpkin_core::data::datapack::load_conditions;
use pumpkin_core::mods::calls;
use pumpkin_core::mods::clients::{ClientMod, ClientNeeds};
use pumpkin_core::mods::commands::{Kind, ModCommand, Part};
use pumpkin_core::mods::data;
use pumpkin_core::mods::operations::{self, Refusal};
use pumpkin_core::mods::{Answer, ModPack, Mods, events, permissions};
use pumpkin_core::server::Server;
use pumpkin_data::Block;
use pumpkin_data::data_component_impl::Rarity;
use pumpkin_data::dimension::Dimension;
use pumpkin_data::effect::StatusEffect;
use pumpkin_data::entity::EntityType;
use pumpkin_data::item::Item;
use pumpkin_data::villager::VillagerProfession;
use pumpkin_mod_loader::conditions::apply;
use pumpkin_mod_loader::declarations::{
    ArgumentKind, Command, CommandPart, ContentKind, Declaration, Shape,
};
use pumpkin_mod_loader::host::{self, ModHost};
use pumpkin_mod_loader::runtime::{HostOperations, RunError, Status};
use pumpkin_mod_loader::server_plan::HostProfile;
use pumpkin_mod_loader::startup::{LoadedFolder, load_folder};
use pumpkin_util::PermissionLvl;
use pumpkin_world::generation::generator::WorldgenOverlay;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock, Weak};
use tracing::{error, info, warn};
use uuid::Uuid;

/// The version of the interface between this server and mods.
const INTERFACE: semver::Version = semver::Version::new(0, 2, 0);

/// Passes what mods ask on to the game.
struct GameOperations {
    server: OnceLock<Weak<Server>>,
    /// The permissions of each mod.
    grants: BTreeMap<String, BTreeSet<String>>,
    tasks: Tasks,
    /// The version and shape of what the mods save.
    data: BTreeMap<String, (i32, Vec<Shape>)>,
}

impl GameOperations {
    fn has_entity(&self, id: Uuid) -> bool {
        let server = self.server.get().and_then(Weak::upgrade);
        server.is_some_and(|server| {
            let worlds = server.worlds.load();
            let mut worlds = worlds.iter();
            worlds.any(|world| world.get_entity_by_uuid(id).is_some())
        })
    }
}

impl HostOperations for GameOperations {
    fn call(&self, _: u32, _: &[u8], _: usize) -> Result<Vec<u8>, Status> {
        Err(Status::WrongScope)
    }

    fn call_from(
        &self,
        id: &str,
        operation: u32,
        request: &[u8],
        most: usize,
    ) -> Result<Vec<u8>, Status> {
        if matches!(operation, mod_tasks::PLAN..=mod_tasks::DROP_FOR) {
            let here = |entity| self.has_entity(entity);
            return self.tasks.change(id, operation, request, here);
        }
        if operation == calls::NOTE {
            return calls::note(id, request)
                .map(|()| Vec::new())
                .ok_or(Status::Malformed);
        }
        let server = self.server.get().and_then(Weak::upgrade);
        let server = server.ok_or(Status::WrongScope)?;
        if operation == calls::PART {
            return calls::part(request, &server.timings)
                .map(|()| Vec::new())
                .ok_or(Status::Malformed);
        }
        if matches!(operation, data::READ | data::WRITE) {
            let version = |name: &str, new: Option<&[u8]>| {
                let (version, shape) = self.data.get(&format!("{id}:{name}"))?;
                let fits = new.is_none_or(|new| Shape::fits(shape, new));
                fits.then_some(*version)
            };
            let reply = data::call(&server, id, version, operation, request).map_err(status)?;
            return (reply.len() <= most).then_some(reply).ok_or(Status::Limit);
        }
        let grants = self.grants.get(id);
        let allowed = |name: &str| grants.is_some_and(|grants| grants.contains(name));
        let reply = match operations::read(&server, operation, request) {
            Err(Refusal::Unsupported) => {
                operations::change(&server, id, allowed, operation, request)
            }
            reply => reply,
        };
        let reply = reply.map_err(status)?;
        if reply.len() > most {
            return Err(Status::Limit);
        }
        Ok(reply)
    }

    fn begin(&self, id: &str, export: &str, request: &[u8]) -> u64 {
        calls::begin(id, export, request)
    }

    fn end(&self, number: u64, failed: bool) {
        let server = self.server.get().and_then(Weak::upgrade);
        calls::end(
            number,
            failed,
            server.as_deref().map(|server| &server.timings),
        );
    }
}

const fn status(refusal: Refusal) -> Status {
    match refusal {
        Refusal::Unsupported => Status::Unsupported,
        Refusal::Malformed => Status::Malformed,
        Refusal::Limit => Status::Limit,
        Refusal::Denied => Status::Denied,
        Refusal::Gone => Status::InvalidTarget,
        Refusal::Unloaded => Status::Unloaded,
        Refusal::Busy => Status::Conflict,
    }
}

struct LoadedMods {
    host: ModHost,
    data: Vec<(String, PathBuf)>,
    needs: ClientNeeds,
    game: Arc<GameOperations>,
    operations: Arc<dyn HostOperations>,
}

/// The mods in the `mods` folder, or nothing if there are none. Call it before `world` is opened.
pub fn load(
    directory: &Path,
    world: &Path,
    config: &ModsConfig,
) -> Result<Option<Arc<dyn Mods>>, String> {
    let loaded = start(directory, config)?;
    check_conditions(loaded.as_ref());
    let content = loaded.as_ref().map_or(&[][..], |mods| mods.host.content());
    remember_old_world(world)?;
    publish(content, world).map_err(|error| format!("The mods could not be loaded: {error}"))?;
    let Some(loaded) = loaded else {
        return Ok(None);
    };
    let mut needs = client_needs(&loaded);
    let roots = loaded.data.iter().map(|(_, root)| root.as_path());
    let changed = mod_item_changes::publish(roots)
        .map_err(|error| format!("The mods could not be loaded: {error}"))?;
    for (item, components) in changed {
        needs.add_item_change(item.id, &components);
    }
    let LoadedFolder {
        host,
        versions,
        data,
        grants,
        ..
    } = loaded;
    mod_workers::publish_steps(data.iter().map(|(_, root)| root.as_path()));
    let versions = versions.into_iter();
    calls::list(versions.map(|(id, version)| (id, version.to_string())));
    let ids: Vec<_> = host.ids().collect();
    info!("Loaded {} mod(s): {}", ids.len(), ids.join(", "));
    let tasks = Tasks::open(world)
        .map_err(|error| format!("The tasks of mods could not be read: {error}"))?;
    let game = Arc::new(GameOperations {
        server: OnceLock::new(),
        grants,
        tasks,
        data: shapes(host.content()),
    });
    Ok(Some(Arc::new(LoadedMods {
        host,
        data,
        needs,
        operations: game.clone(),
        game,
    })))
}

/// Lets the files of data packs ask for mods and settings, also when there are no mods.
fn check_conditions(loaded: Option<&LoadedFolder>) {
    let host = loaded.map(|loaded| &loaded.host);
    let ids = host.into_iter().flat_map(ModHost::ids).map(str::to_owned);
    let ids: Vec<_> = ids.collect();
    let settings = host.map(|host| host.settings().clone()).unwrap_or_default();
    load_conditions::set_check(Box::new(move |file| {
        let mods = ids.iter().map(String::as_str).collect();
        let file = apply(file.as_bytes(), &mods, &settings).map_err(|error| error.to_string())?;
        let text = file.map(|file| String::from_utf8(file.into_owned()));
        text.transpose().map_err(|error| error.to_string())
    }));
}

fn start(directory: &Path, config: &ModsConfig) -> Result<Option<LoadedFolder>, String> {
    if !config.enabled {
        return Ok(None);
    }
    let keys = config.trusted_keys.iter().map(|key| {
        read_key(key).ok_or_else(|| format!("{key:?} in trusted_keys is not 64 hexadecimal digits"))
    });
    let grants = config
        .permissions
        .iter()
        .map(|(id, permissions)| (id.clone(), permissions.iter().cloned().collect()));
    let answers = directory.join("mods/.permissions");
    let profile = HostProfile {
        ask: Some(Box::new(move |package, missing| {
            let manifest = package.manifest();
            let version = manifest.version.to_string();
            permissions::decide(&answers, package.digest(), missing, |open| {
                permissions::ask(&manifest.id, &version, open)
            })
        })),
        abi_versions: BTreeSet::from([INTERFACE]),
        grants: grants.collect(),
        trusted_keys: keys.collect::<Result<_, _>>()?,
        require_signatures: config.require_signatures,
        ..HostProfile::default()
    };
    let loaded = load_folder(&directory.join("mods"), &profile, &events(), |problem| {
        warn!("{problem}");
    })
    .map_err(|error| format!("The mods could not be loaded: {error}"))?;
    let any = loaded.host.ids().next().is_some();
    Ok(any.then_some(loaded))
}

fn client_needs(loaded: &LoadedFolder) -> ClientNeeds {
    let hexadecimal = |bytes: &[u8; 32]| {
        let digits = bytes.iter().map(|byte| format!("{byte:02x}"));
        digits.collect::<String>()
    };
    let mods = loaded.for_clients.iter().map(|needed| ClientMod {
        id: needed.id.clone(),
        version: needed.version.to_string(),
        files: needed.files.as_ref().map(hexadecimal),
    });
    let mut needs = ClientNeeds {
        mods: mods.collect(),
        ..ClientNeeds::default()
    };
    for needed in &loaded.for_clients {
        for (name, value) in loaded.host.settings().of(&needed.id) {
            needs.add_setting(name, value);
        }
    }
    for declaration in loaded.host.content() {
        match declaration {
            Declaration::Channel { name, joining } => {
                needs.channels.insert(name.clone(), *joining);
            }
            Declaration::Content {
                kind,
                name,
                description,
            } => {
                let (kind, number, state) = match kind {
                    ContentKind::Block => {
                        let block = Block::from_name(name).unwrap_or(&Block::AIR);
                        ("block", block.id.as_u16(), block.states[0].id.as_u16())
                    }
                    ContentKind::Item => {
                        let item = Item::from_registry_key(name).unwrap_or(&Item::AIR);
                        ("item", item.id, 0)
                    }
                    ContentKind::Mob => {
                        let mob = EntityType::from_name(name).map_or(0, |mob| mob.id);
                        ("mob", mob, 0)
                    }
                    ContentKind::Effect => {
                        let effect = StatusEffect::from_minecraft_name(name);
                        ("effect", effect.map_or(0, |effect| effect.id.into()), 0)
                    }
                    ContentKind::Rarity => {
                        let rarity = Rarity::from_name(name).unwrap_or_default();
                        ("rarity", u16::try_from(rarity.to_id()).unwrap_or(0), 0)
                    }
                    ContentKind::Job => {
                        let job = VillagerProfession::from_name(name);
                        let number = job.map_or(0, VillagerProfession::to_i32);
                        ("job", u16::try_from(number).unwrap_or(0), 0)
                    }
                    // Only the server counts mobs.
                    ContentKind::MobGroup => continue,
                };
                needs.add_content(kind, name, number, state, description);
            }
            _ => {}
        }
    }
    let blocks = loaded.host.content().iter().filter_map(|declaration| {
        let Declaration::Content { kind, name, .. } = declaration else {
            return None;
        };
        matches!(kind, ContentKind::Block).then(|| Block::from_name(name))?
    });
    needs.add_replaceable(blocks);
    needs
}

fn read_key(digits: &str) -> Option<[u8; 32]> {
    if digits.len() != 64 || !digits.bytes().all(|digit| digit.is_ascii_hexdigit()) {
        return None;
    }
    let mut key = [0; 32];
    for (index, byte) in key.iter_mut().enumerate() {
        *byte = u8::from_str_radix(digits.get(index * 2..index * 2 + 2)?, 16).ok()?;
    }
    Some(key)
}

fn shapes(content: &[Declaration]) -> BTreeMap<String, (i32, Vec<Shape>)> {
    let shapes = content.iter().filter_map(|declaration| match declaration {
        Declaration::Data {
            name,
            version,
            shape,
        } => Some((name.clone(), (version.cast_signed(), shape.clone()))),
        _ => None,
    });
    shapes.collect()
}

fn read_command(command: &Command) -> ModCommand {
    let part = |part: &CommandPart| match part {
        CommandPart::Fixed(word) => Part::Fixed(word.clone()),
        CommandPart::Argument { name, kind } => Part::Argument {
            name: name.clone(),
            kind: match *kind {
                ArgumentKind::Word => Kind::Word,
                ArgumentKind::Text => Kind::Text,
                ArgumentKind::Flag => Kind::Flag,
                ArgumentKind::Integer { min, max } => Kind::Integer { min, max },
                ArgumentKind::Number { min, max } => Kind::Number { min, max },
                ArgumentKind::Block => Kind::Block,
                ArgumentKind::Entities => Kind::Entities,
                ArgumentKind::Players => Kind::Players,
            },
        },
    };
    let forms = command.forms.iter();
    ModCommand {
        name: command.name.clone(),
        description: command.description.clone(),
        level: match command.level {
            0 => PermissionLvl::Zero,
            1 => PermissionLvl::One,
            2 => PermissionLvl::Two,
            3 => PermissionLvl::Three,
            _ => PermissionLvl::Four,
        },
        forms: forms.map(|form| form.iter().map(part).collect()).collect(),
    }
}

fn report(failed: &[RunError]) {
    for error in failed {
        error!("{error}. It does not run until the server starts again.");
    }
}

impl Mods for LoadedMods {
    fn connect(&self, server: Weak<Server>) {
        let _ = self.game.server.set(server);
    }

    fn data_packs(&self) -> Vec<ModPack> {
        let pack = |(id, root): &(String, PathBuf)| ModPack {
            id: id.clone(),
            root: root.clone(),
        };
        self.data.iter().map(pack).collect()
    }

    fn world_workers(&self, dimension: &Dimension, seed: u64) -> Vec<WorldgenOverlay> {
        mod_workers::load(&self.data_packs(), dimension, seed)
    }

    fn client_needs(&self) -> &ClientNeeds {
        &self.needs
    }

    fn tick(&self, time: i64) {
        let here = |entity| self.game.has_entity(entity);
        for task in self.game.tasks.take_due(time, here) {
            let (owner, name) = (&task.owner, &task.name);
            report(
                &self
                    .host
                    .run_task(owner, name, &task.data, &self.operations),
            );
        }
        self.game.tasks.save();
    }

    fn entity_gone(&self, id: Uuid) {
        self.game.tasks.forget(id);
    }

    fn commands(&self) -> Vec<ModCommand> {
        let content = self.host.content().iter();
        let commands = content.filter_map(|declaration| match declaration {
            Declaration::Command(command) => Some(read_command(command)),
            _ => None,
        });
        commands.collect()
    }

    fn run_command(&self, name: &str, data: &[u8]) -> Option<Vec<u8>> {
        let (reply, failed) = self.host.run_command(name, data, &self.operations);
        report(&failed);
        reply
    }

    fn run_hook(&self, name: &str, data: &[u8]) -> Option<Vec<u8>> {
        let (reply, failed) = self.host.run_hook(name, data, &self.operations);
        report(&failed);
        reply
    }

    fn listens(&self, event: &str) -> bool {
        self.host.listens(event)
    }

    fn notify(&self, event: &str, data: &[u8]) {
        report(&self.host.notify(event, data, &self.operations));
    }

    fn ask(&self, event: &str, data: Vec<u8>, valid: &dyn Fn(&[u8]) -> bool) -> (Answer, Vec<u8>) {
        let asked = self.host.ask(event, data, valid, &self.operations);
        report(&asked.failed);
        let answer = match asked.answer {
            host::Answer::Usual => Answer::Usual,
            host::Answer::Yes => Answer::Yes,
            host::Answer::No => Answer::No,
        };
        (answer, asked.data)
    }
}

#[cfg(test)]
mod tests {
    use super::read_key;
    use pumpkin_config::ModsConfig;

    #[test]
    fn keys_are_hexadecimal() {
        assert_eq!(read_key(&"0a".repeat(32)), Some([10; 32]));
        assert_eq!(read_key(&"0a".repeat(31)), None);
        assert_eq!(read_key(&"+a".repeat(32)), None);
    }

    #[test]
    fn a_server_without_mods_has_none() {
        let directory = tempfile::tempdir().unwrap();
        assert!(matches!(
            super::start(directory.path(), &ModsConfig::default()),
            Ok(None)
        ));
    }
}
