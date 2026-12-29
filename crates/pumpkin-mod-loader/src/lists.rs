//! The lists that mods open for each other.
use crate::declarations::Declaration;
use std::collections::BTreeMap;

/// The entries of each list by their names.
#[derive(Default)]
pub struct Lists(BTreeMap<String, BTreeMap<String, Vec<u8>>>);

impl Lists {
    /// Takes the lists and entries out of `content`. Fails with the name of an entry and its list
    /// if no mod opened that list.
    pub fn take(content: &mut Vec<Declaration>) -> Result<Self, (String, String)> {
        let mut lists = BTreeMap::new();
        let mut entries = Vec::new();
        let mut others = Vec::with_capacity(content.len());
        for declaration in content.drain(..) {
            match declaration {
                Declaration::List { name } => {
                    lists.insert(name, BTreeMap::new());
                }
                Declaration::ListEntry { name, list, data } => entries.push((name, list, data)),
                other => others.push(other),
            }
        }
        *content = others;
        for (name, list, data) in entries {
            let Some(found) = lists.get_mut(&list) else {
                return Err((name, list));
            };
            found.insert(name, data);
        }
        Ok(Self(lists))
    }

    /// The length of the name, the name and the data. Nothing after the last entry.
    pub fn entry(&self, list: &str, index: usize) -> Option<Vec<u8>> {
        let (name, data) = self.0.get(list)?.iter().nth(index)?;
        let length = (name.len() as u32).to_be_bytes();
        Some([&length, name.as_bytes(), data].concat())
    }
}

#[cfg(test)]
mod tests {
    use super::Lists;
    use crate::declarations::Declaration;

    #[test]
    fn an_entry_of_another_mod_is_found_and_needs_its_list() {
        let entry = |name: &str, data: u8| Declaration::ListEntry {
            name: name.into(),
            list: "wires:kinds".into(),
            data: vec![data],
        };
        let list = Declaration::List {
            name: "wires:kinds".into(),
        };
        // The order of the mods makes no difference.
        let mut content = vec![entry("lamps:thin", 2), entry("bells:loud", 1), list];
        let lists = Lists::take(&mut content).unwrap();
        assert!(content.is_empty());
        let first = lists.entry("wires:kinds", 0).unwrap();
        assert_eq!(first, b"\0\0\0\x0abells:loud\x01");
        assert!(lists.entry("wires:kinds", 1).is_some());
        assert_eq!(lists.entry("wires:kinds", 2), None);
        assert_eq!(lists.entry("wires:other", 0), None);

        let missing = Lists::take(&mut vec![entry("lamps:thin", 2)]).err();
        let names = ("lamps:thin".to_owned(), "wires:kinds".to_owned());
        assert_eq!(missing, Some(names));
    }
}
