//! What the values of events and calls look like.
use crate::{Data, Input, Result, Status, record};
use alloc::borrow::ToOwned;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use core::fmt::{self, Display, Formatter, Write};

/// The number of a block state. It is only the same until the server stops, so save the name and
/// the properties instead.
pub type State = u16;

record! {
    /// The place of a block.
    #[derive(Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
    pub struct Pos {
        pub x: i32,
        pub y: i32,
        pub z: i32,
    }

    /// A place, or a movement.
    #[derive(Copy, PartialEq)]
    pub struct Vec3 {
        pub x: f64,
        pub y: f64,
        pub z: f64,
    }
}

impl Pos {
    #[must_use]
    pub const fn new(x: i32, y: i32, z: i32) -> Self {
        Self { x, y, z }
    }

    /// The middle of the block.
    #[must_use]
    pub fn center(self) -> Vec3 {
        let middle = |start| f64::from(start) + 0.5;
        Vec3::new(middle(self.x), middle(self.y), middle(self.z))
    }
}

impl Vec3 {
    #[must_use]
    pub const fn new(x: f64, y: f64, z: f64) -> Self {
        Self { x, y, z }
    }
}

/// The id of an entity or player.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Id(pub [u8; 16]);

impl Data for Id {
    fn write(&self, out: &mut Vec<u8>) {
        out.extend(self.0);
    }
    fn read(input: &mut Input<'_>) -> Result<Self> {
        let bytes = input.take(16)?;
        bytes.try_into().map(Self).map_err(|_| Status::Malformed)
    }
}

/// The usual form with lines between the parts.
impl Display for Id {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        for (index, byte) in self.0.iter().enumerate() {
            if matches!(index, 4 | 6 | 8 | 10) {
                f.write_str("-")?;
            }
            write!(f, "{byte:02x}")?;
        }
        Ok(())
    }
}

/// A text for players, as the JSON of a text component.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Text(pub String);

impl Text {
    /// Exactly these words.
    #[must_use]
    pub fn plain(words: &str) -> Self {
        Self(format!("{{\"text\":{}}}", quoted(words)))
    }

    /// The words that clients have in their language for `key`.
    #[must_use]
    pub fn translated(key: &str) -> Self {
        Self(format!("{{\"translate\":{}}}", quoted(key)))
    }
}

fn quoted(words: &str) -> String {
    let mut json = String::from("\"");
    for character in words.chars() {
        match character {
            '"' | '\\' => json.extend(['\\', character]),
            character if character < ' ' => {
                let _ = write!(json, "\\u{:04x}", u32::from(character));
            }
            character => json.push(character),
        }
    }
    json.push('"');
    json
}

impl From<&str> for Text {
    fn from(words: &str) -> Self {
        Self::plain(words)
    }
}

impl Data for Text {
    fn write(&self, out: &mut Vec<u8>) {
        self.0.write(out);
    }
    fn read(input: &mut Input<'_>) -> Result<Self> {
        input.read().map(Self)
    }
}

const END: u8 = 0;
const INT: u8 = 3;
const STRING: u8 = 8;
const COMPOUND: u8 = 10;
const EMPTY_COMPOUND: &[u8] = &[END];

/// Some items of one kind.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stack {
    /// Such as `minecraft:stick`. An empty stack has `minecraft:air`.
    pub item: String,
    pub count: i32,
    /// The inside of the NBT compound with the components that differ from the usual ones.
    pub components: Vec<u8>,
}

impl Stack {
    #[must_use]
    pub fn new(item: &str, count: i32) -> Self {
        Self {
            item: item.to_owned(),
            count,
            components: EMPTY_COMPOUND.to_vec(),
        }
    }

    #[must_use]
    pub fn empty() -> Self {
        Self::new("minecraft:air", 0)
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.count <= 0 || self.item == "minecraft:air"
    }
}

/// NBT, or nothing for an empty stack.
impl Data for Stack {
    fn write(&self, out: &mut Vec<u8>) {
        let mut nbt = Vec::new();
        if !self.is_empty() {
            nbt.push(COMPOUND);
            write_name(STRING, "id", &mut nbt);
            write_nbt_text(&self.item, &mut nbt);
            write_name(INT, "count", &mut nbt);
            self.count.write(&mut nbt);
            write_name(COMPOUND, "components", &mut nbt);
            nbt.extend(&self.components);
            nbt.push(END);
        }
        nbt.write(out);
    }

    fn read(input: &mut Input<'_>) -> Result<Self> {
        let length: u32 = input.read()?;
        let mut nbt = Input::new(input.take(length as usize)?);
        if length == 0 {
            return Ok(Self::empty());
        }
        if nbt.read::<u8>()? != COMPOUND {
            return Err(Status::Malformed);
        }
        let mut stack = Self::new("", 1);
        loop {
            let kind: u8 = nbt.read()?;
            if kind == END {
                return Ok(stack);
            }
            let name = read_nbt_text(&mut nbt)?;
            match (kind, name) {
                (STRING, b"id") => {
                    let item = core::str::from_utf8(read_nbt_text(&mut nbt)?);
                    item.map_err(|_| Status::Malformed)?
                        .clone_into(&mut stack.item);
                }
                (INT, b"count") => stack.count = nbt.read()?,
                (COMPOUND, b"components") => {
                    let all = nbt;
                    skip(kind, &mut nbt, 0)?;
                    let length = all.left() - nbt.left();
                    stack.components = { all }.take(length)?.to_vec();
                }
                _ => skip(kind, &mut nbt, 0)?,
            }
        }
    }
}

fn write_name(kind: u8, name: &str, out: &mut Vec<u8>) {
    out.push(kind);
    write_nbt_text(name, out);
}

fn write_nbt_text(text: &str, out: &mut Vec<u8>) {
    (text.len() as u16).write(out);
    out.extend(text.as_bytes());
}

fn read_nbt_text<'a>(input: &mut Input<'a>) -> Result<&'a [u8]> {
    let length: u16 = input.read()?;
    input.take(length.into())
}

/// Leaves out one value.
fn skip(kind: u8, input: &mut Input<'_>, depth: u32) -> Result {
    const MOST: u32 = 64;
    if depth > MOST {
        return Err(Status::Malformed);
    }
    let mut leave = |size: u32| {
        let count: u32 = input.read()?;
        let bytes = count.checked_mul(size).ok_or(Status::Malformed)?;
        input.take(bytes as usize).map(drop)
    };
    match kind {
        1 => input.take(1).map(drop),
        2 => input.take(2).map(drop),
        INT | 5 => input.take(4).map(drop),
        4 | 6 => input.take(8).map(drop),
        7 => leave(1),
        11 => leave(4),
        12 => leave(8),
        STRING => read_nbt_text(input).map(drop),
        9 => {
            let kind: u8 = input.read()?;
            let count: u32 = input.read()?;
            if kind == END {
                return Ok(());
            }
            (0..count).try_for_each(|_| skip(kind, input, depth + 1))
        }
        COMPOUND => loop {
            let kind: u8 = input.read()?;
            if kind == END {
                return Ok(());
            }
            read_nbt_text(input)?;
            skip(kind, input, depth + 1)?;
        },
        _ => Err(Status::Malformed),
    }
}

#[cfg(test)]
mod tests {
    use super::{Id, Stack, Text};
    use crate::Data;
    use alloc::string::ToString;

    #[test]
    fn a_stack_keeps_components_it_does_not_know() {
        let mut stack = Stack::new("minecraft:stick", 3);
        // A list of two longs, a byte array and a text.
        stack.components = b"\x09\0\x01l\x04\0\0\0\x020123456789abcdef\
            \x07\0\x01b\0\0\0\x03xyz\x08\0\x01t\0\x02hi\0"
            .to_vec();
        assert_eq!(Stack::from_bytes(&stack.bytes()), Ok(stack));
        assert_eq!(Stack::empty().bytes(), [0; 4]);
        assert!(Stack::from_bytes(&[0; 4]).is_ok_and(|stack| stack.is_empty()));
    }

    #[test]
    fn texts_and_ids_have_their_usual_form() {
        assert_eq!(Text::plain("a \"b\"\n").0, r#"{"text":"a \"b\"\u000a"}"#);
        let id = Id(*b"0123456789abcdef").to_string();
        assert_eq!(id, "30313233-3435-3637-3839-616263646566");
    }
}
