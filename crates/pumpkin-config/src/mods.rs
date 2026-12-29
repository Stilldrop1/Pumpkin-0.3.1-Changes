use std::collections::HashMap;

use serde::{Deserialize, Serialize};

/// Which mods the server loads from the `mods` folder.
#[derive(Deserialize, Serialize, Clone, Debug, PartialEq, Eq, toml_spanner::Toml)]
#[serde(default)]
#[toml(ignore_unknown_fields, recoverable)]
pub struct ModsConfig {
    /// Whether mods are loaded.
    #[toml(default = Self::default().enabled)]
    pub enabled: bool,
    /// Whether every mod needs a signature of one of the `trusted_keys`.
    #[toml(default = Self::default().require_signatures)]
    pub require_signatures: bool,
    /// The public keys of mod authors, each as 64 hexadecimal digits.
    #[toml(default = Self::default().trusted_keys)]
    pub trusted_keys: Vec<String>,
    /// The permissions of each mod, by the id of the mod. They also count for newer versions of it.
    /// For others, the server asks in the console, and remembers the answer until the mod changes.
    ///
    /// ```toml
    /// [mods.permissions]
    /// my_mod = ["pumpkin:network"]
    /// ```
    #[toml(default = Self::default().permissions)]
    pub permissions: HashMap<String, Vec<String>>,
}

impl Default for ModsConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            require_signatures: false,
            trusted_keys: Vec::new(),
            permissions: HashMap::new(),
        }
    }
}
