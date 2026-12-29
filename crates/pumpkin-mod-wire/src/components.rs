//! Mod item components a client may show (snapshot version 3).
//!
//! The snapshot names each network component, its value type, an optional label
//! and the defaults of the pack's items. Stack values travel inside the item's
//! `minecraft:custom_data`, under [`SECTION`].
use crate::{WireError, key};
use std::collections::{BTreeMap, BTreeSet};

/// The custom-data section holding network components on a stack.
pub const SECTION: &str = "pumpkin:components";
pub const MAX_COMPONENTS: usize = 4096;
pub const MAX_DEFAULTS: usize = 65_536;
const MAX_VALUE: u32 = 1 << 16;
const MAX_LABEL: usize = 128;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Codec {
    Flag,
    Int { min: i64, max: i64 },
    Text { max_bytes: u32 },
    Bytes { max_bytes: u32 },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Value {
    Flag(bool),
    Int(i64),
    Text(String),
    Bytes(Vec<u8>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Component {
    pub id: String,
    pub codec: Codec,
    /// Item text for this component; `{}` is replaced by the value. A component
    /// without a label is known to the client but not shown.
    pub label: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Default {
    pub item: String,
    pub component: String,
    pub value: Value,
}

/// A label is one printable line with at most one `{}`.
pub fn valid_label(label: &str) -> bool {
    !label.is_empty()
        && label.len() <= MAX_LABEL
        && !label.chars().any(char::is_control)
        && label.matches("{}").count() <= 1
}

impl Codec {
    #[must_use]
    pub fn accepts(self, value: &Value) -> bool {
        match (self, value) {
            (Self::Flag, Value::Flag(_)) => true,
            (Self::Int { min, max }, Value::Int(value)) => (min..=max).contains(value),
            (Self::Text { max_bytes }, Value::Text(text)) => text.len() <= max_bytes as usize,
            (Self::Bytes { max_bytes }, Value::Bytes(bytes)) => bytes.len() <= max_bytes as usize,
            _ => false,
        }
    }
    pub(crate) fn valid(self) -> bool {
        match self {
            Self::Flag => true,
            Self::Int { min, max } => min <= max,
            Self::Text { max_bytes } | Self::Bytes { max_bytes } => {
                (1..=MAX_VALUE).contains(&max_bytes)
            }
        }
    }
}

impl Component {
    /// The item text for a value, or nothing when it has no label, the value
    /// does not fit the component, or a flag is off.
    #[must_use]
    pub fn line(&self, value: &Value) -> Option<String> {
        let label = self.label.as_deref()?;
        if !self.codec.accepts(value) {
            return None;
        }
        let shown = match value {
            Value::Flag(false) => return None,
            Value::Flag(true) => "yes".into(),
            Value::Int(value) => value.to_string(),
            Value::Text(text) => text.chars().filter(|c| !c.is_control()).collect(),
            Value::Bytes(bytes) => format!("{} bytes", bytes.len()),
        };
        Some(label.replacen("{}", &shown, 1))
    }
}

pub(crate) fn validate(
    components: &[Component],
    defaults: &[Default],
    items: &BTreeSet<&String>,
) -> Result<(), WireError> {
    if components.len() > MAX_COMPONENTS || defaults.len() > MAX_DEFAULTS {
        return Err(WireError::Limit);
    }
    let mut known = BTreeMap::new();
    for component in components {
        if !key(&component.id)
            || !component.codec.valid()
            || component
                .label
                .as_deref()
                .is_some_and(|label| !valid_label(label))
            || known.insert(&component.id, component.codec).is_some()
        {
            return Err(WireError::Definition("item component"));
        }
    }
    let mut seen = BTreeSet::new();
    for default in defaults {
        if !items.contains(&default.item)
            || !known
                .get(&default.component)
                .is_some_and(|codec| codec.accepts(&default.value))
            || !seen.insert((&default.item, &default.component))
        {
            return Err(WireError::Definition("item component default"));
        }
    }
    Ok(())
}

impl crate::Writer {
    fn i64(&mut self, value: i64) -> Result<(), WireError> {
        self.raw(&value.to_be_bytes())
    }
    pub(crate) fn components(
        &mut self,
        components: &[Component],
        defaults: &[Default],
    ) -> Result<(), WireError> {
        let mut components: Vec<_> = components.iter().collect();
        components.sort_by(|a, b| a.id.cmp(&b.id));
        self.count(components.len())?;
        for component in components {
            self.text(&component.id)?;
            self.codec(component.codec)?;
            self.raw(&[u8::from(component.label.is_some())])?;
            if let Some(label) = &component.label {
                self.text(label)?;
            }
        }
        let mut defaults: Vec<_> = defaults.iter().collect();
        defaults.sort_by(|a, b| (&a.item, &a.component).cmp(&(&b.item, &b.component)));
        self.count(defaults.len())?;
        for default in defaults {
            self.text(&default.item)?;
            self.text(&default.component)?;
            self.value(&default.value)?;
        }
        Ok(())
    }
    pub(crate) fn attachments(
        &mut self,
        attachments: &[crate::attachments::Attachment],
    ) -> Result<(), WireError> {
        let mut attachments: Vec<_> = attachments.iter().collect();
        attachments.sort_by(|a, b| a.id.cmp(&b.id));
        self.count(attachments.len())?;
        for attachment in attachments {
            self.text(&attachment.id)?;
            self.u32(attachment.holder.tag())?;
            self.codec(attachment.codec)?;
        }
        Ok(())
    }
    fn codec(&mut self, codec: Codec) -> Result<(), WireError> {
        match codec {
            Codec::Flag => self.u32(0),
            Codec::Int { min, max } => {
                self.u32(1)?;
                self.i64(min)?;
                self.i64(max)
            }
            Codec::Text { max_bytes } => {
                self.u32(2)?;
                self.u32(max_bytes)
            }
            Codec::Bytes { max_bytes } => {
                self.u32(3)?;
                self.u32(max_bytes)
            }
        }
    }
    pub(crate) fn value(&mut self, value: &Value) -> Result<(), WireError> {
        match value {
            Value::Flag(value) => {
                self.u32(0)?;
                self.raw(&[u8::from(*value)])
            }
            Value::Int(value) => {
                self.u32(1)?;
                self.i64(*value)
            }
            Value::Text(text) => {
                self.u32(2)?;
                self.text(text)
            }
            Value::Bytes(bytes) => {
                self.u32(3)?;
                self.count(bytes.len())?;
                self.raw(bytes)
            }
        }
    }
}

impl crate::Reader<'_> {
    fn i64(&mut self) -> Result<i64, WireError> {
        Ok(i64::from_be_bytes(
            self.take(8)?.try_into().map_err(|_| WireError::Malformed)?,
        ))
    }
    pub(crate) fn flag(&mut self) -> Result<bool, WireError> {
        match self.byte()? {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(WireError::Malformed),
        }
    }
    fn value_bytes(&mut self) -> Result<Vec<u8>, WireError> {
        let length = self.u32()?;
        if length > MAX_VALUE {
            return Err(WireError::Limit);
        }
        self.charge(length as usize)?;
        Ok(self.take(length as usize)?.to_vec())
    }
    pub(crate) fn components(&mut self) -> Result<(Vec<Component>, Vec<Default>), WireError> {
        let components = self.list(MAX_COMPONENTS, 9, |reader| {
            let id = reader.text()?;
            let codec = reader.codec()?;
            let label = if reader.flag()? {
                Some(reader.text()?)
            } else {
                None
            };
            Ok(Component { id, codec, label })
        })?;
        let defaults = self.list(MAX_DEFAULTS, 13, |reader| {
            Ok(Default {
                item: reader.text()?,
                component: reader.text()?,
                value: reader.value()?,
            })
        })?;
        Ok((components, defaults))
    }
    pub(crate) fn attachments(&mut self) -> Result<Vec<crate::attachments::Attachment>, WireError> {
        self.list(crate::attachments::MAX_TYPES, 12, |reader| {
            Ok(crate::attachments::Attachment {
                id: reader.text()?,
                holder: crate::attachments::Kind::from_tag(reader.u32()?)
                    .ok_or(WireError::Malformed)?,
                codec: reader.codec()?,
            })
        })
    }
    fn codec(&mut self) -> Result<Codec, WireError> {
        Ok(match self.u32()? {
            0 => Codec::Flag,
            1 => Codec::Int {
                min: self.i64()?,
                max: self.i64()?,
            },
            2 => Codec::Text {
                max_bytes: self.u32()?,
            },
            3 => Codec::Bytes {
                max_bytes: self.u32()?,
            },
            _ => return Err(WireError::Malformed),
        })
    }
    pub(crate) fn value(&mut self) -> Result<Value, WireError> {
        Ok(match self.u32()? {
            0 => Value::Flag(self.flag()?),
            1 => Value::Int(self.i64()?),
            2 => Value::Text(
                String::from_utf8(self.value_bytes()?).map_err(|_| WireError::Malformed)?,
            ),
            3 => Value::Bytes(self.value_bytes()?),
            _ => return Err(WireError::Malformed),
        })
    }
}
