//! What the clients of players need to know about mods, and the check of it before they join.
//!
//! The server names its mods in the message `pumpkin:mods` and goes on. A client that can load mods
//! answers with its own list on the same channel, and it does so before it answers anything that
//! came later. So a client that does not know about mods is found without waiting for it.
use pumpkin_protocol::ModVersion;
use pumpkin_util::text::TextComponent;
use serde::{Deserialize, Serialize};

pub const CHANNEL: &str = "pumpkin:mods";
const FORMAT: u32 = 1;
const MAX_MODS: usize = 1024;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClientMod {
    pub id: String,
    pub version: String,
    /// The checksum of the files for clients, if the client needs its half of the mod.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub files: Option<String>,
}

/// What a client has to have.
#[derive(Clone, Debug, Default)]
pub struct ClientNeeds {
    /// Even without mods in the list, it has to understand things that mods added.
    pub content: bool,
    pub mods: Vec<ClientMod>,
}

#[derive(Serialize, Deserialize)]
struct List {
    format: u32,
    mods: Vec<ClientMod>,
}

impl ClientNeeds {
    #[must_use]
    pub const fn any(&self) -> bool {
        self.content || !self.mods.is_empty()
    }

    /// For the server list.
    #[must_use]
    pub fn versions(&self) -> Vec<ModVersion> {
        let version = |needed: &ClientMod| ModVersion {
            id: needed.id.clone(),
            version: needed.version.clone(),
        };
        self.mods.iter().map(version).collect()
    }

    /// The message that asks a client for its mods.
    #[must_use]
    pub fn question(&self) -> Vec<u8> {
        let list = List {
            format: FORMAT,
            mods: self.mods.clone(),
        };
        serde_json::to_vec(&list).unwrap_or_default()
    }

    /// Checks the answer of a client, or that it gave none. Returns why it can not join.
    pub fn check(&self, answer: Option<&[u8]>) -> Result<(), TextComponent> {
        if !self.any() {
            return Ok(());
        }
        let read = |answer| {
            let list = serde_json::from_slice::<List>(answer).ok()?;
            (list.format == FORMAT && list.mods.len() <= MAX_MODS).then_some(list.mods)
        };
        let Some(own) = answer.and_then(read) else {
            let start = "This server needs a client that can load mods";
            return Err(TextComponent::text(
                self.mods.iter().fold(start.to_owned(), |text, needed| {
                    format!("{text}\n{} {}", needed.id, needed.version)
                }),
            ));
        };
        let problem = |needed: &ClientMod| {
            needed.files.as_ref()?;
            let found = own.iter().find(|own| own.id == needed.id);
            let problem = match found {
                None => "missing".to_owned(),
                Some(found) if found.version != needed.version => {
                    format!("you have {:.64}", found.version)
                }
                Some(found) if found.files != needed.files => "its files are different".to_owned(),
                Some(_) => return None,
            };
            Some(format!("{} {} ({problem})", needed.id, needed.version))
        };
        let problems: Vec<_> = self.mods.iter().filter_map(problem).collect();
        if problems.is_empty() {
            return Ok(());
        }
        let list = problems.join("\n");
        Err(TextComponent::text(format!(
            "Your mods do not fit this server\n{list}"
        )))
    }
}

#[cfg(test)]
pub mod tests {
    use super::{ClientMod, ClientNeeds, List, TextComponent};

    #[must_use]
    pub fn needs() -> ClientNeeds {
        let needed = |id: &str, files: Option<&str>| ClientMod {
            id: id.into(),
            version: "1.2.0".into(),
            files: files.map(str::to_owned),
        };
        ClientNeeds {
            content: true,
            mods: vec![
                needed("lamps", Some("aa")),
                needed("gears", Some("bb")),
                needed("stones", None),
            ],
        }
    }

    #[test]
    fn the_missing_mods_are_named() {
        let needs = needs();
        let answer = |change: &dyn Fn(&mut Vec<ClientMod>)| {
            let mut list: List = serde_json::from_slice(&needs.question()).unwrap();
            list.mods.pop();
            change(&mut list.mods);
            let answer = serde_json::to_vec(&list).unwrap();
            let refused = needs.check(Some(&answer)).err();
            refused.map(TextComponent::get_text)
        };
        assert_eq!(answer(&|_| {}), None);
        let wrong = answer(&|mods| {
            mods.remove(0);
            mods[0].version = "1.0.0".into();
        });
        let wrong = wrong.unwrap();
        assert!(wrong.contains("lamps 1.2.0 (missing)"));
        assert!(wrong.contains("gears 1.2.0 (you have 1.0.0)"));
        assert!(!wrong.contains("stones"));
        let other = answer(&|mods| mods[0].files = Some("cc".into())).unwrap();
        assert!(other.contains("lamps 1.2.0 (its files are different)"));

        let none = needs.check(None).err().unwrap().get_text();
        assert!(none.contains("stones 1.2.0"));
        assert!(ClientNeeds::default().check(None).is_ok());
    }
}
