//! The form that all data has. Numbers are big-endian, and lists and texts start with a length.
use crate::{Result, Status};
use alloc::borrow::ToOwned;
use alloc::string::String;
use alloc::vec::Vec;
use core::ops::Deref;

/// Data that comes from the server or from another mod, and what is left of it.
#[derive(Clone, Copy, Debug)]
pub struct Input<'a>(&'a [u8]);

impl<'a> Input<'a> {
    #[must_use]
    pub const fn new(data: &'a [u8]) -> Self {
        Self(data)
    }

    /// Reads the next value.
    pub fn read<T: Data>(&mut self) -> Result<T> {
        T::read(self)
    }

    /// Everything that is left.
    pub const fn rest(&mut self) -> &'a [u8] {
        let rest = self.0;
        self.0 = &[];
        rest
    }

    #[must_use]
    pub const fn left(&self) -> usize {
        self.0.len()
    }

    pub fn take(&mut self, count: usize) -> Result<&'a [u8]> {
        let (head, tail) = self.0.split_at_checked(count).ok_or(Status::Malformed)?;
        self.0 = tail;
        Ok(head)
    }

    /// Reads a text without copying it.
    pub fn text(&mut self) -> Result<&'a str> {
        let length: u32 = self.read()?;
        core::str::from_utf8(self.take(length as usize)?).map_err(|_| Status::Malformed)
    }
}

/// Something that can be sent and read.
pub trait Data: Sized {
    fn write(&self, out: &mut Vec<u8>);
    fn read(input: &mut Input<'_>) -> Result<Self>;

    /// The value alone.
    fn bytes(&self) -> Vec<u8> {
        let mut out = Vec::new();
        self.write(&mut out);
        out
    }

    /// Reads a value that has nothing after it.
    fn from_bytes(data: &[u8]) -> Result<Self> {
        let mut input = Input::new(data);
        let value = Self::read(&mut input)?;
        input.0.is_empty().then_some(value).ok_or(Status::Malformed)
    }
}

pub fn write_text(text: &str, out: &mut Vec<u8>) {
    (text.len() as u32).write(out);
    out.extend(text.as_bytes());
}

macro_rules! numbers {
    ($($number:ty),*) => {$(
        impl Data for $number {
            fn write(&self, out: &mut Vec<u8>) {
                out.extend(self.to_be_bytes());
            }
            fn read(input: &mut Input<'_>) -> Result<Self> {
                let bytes = input.take(size_of::<Self>())?;
                bytes.try_into().map(Self::from_be_bytes).map_err(|_| Status::Malformed)
            }
        }
    )*};
}
numbers!(u8, u16, i16, u32, i32, u64, i64, f32, f64);

/// For calls that need no data or answer nothing.
impl Data for () {
    fn write(&self, _out: &mut Vec<u8>) {}
    fn read(_input: &mut Input<'_>) -> Result<Self> {
        Ok(())
    }
}

impl Data for bool {
    fn write(&self, out: &mut Vec<u8>) {
        out.push(u8::from(*self));
    }
    fn read(input: &mut Input<'_>) -> Result<Self> {
        match input.read::<u8>()? {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(Status::Malformed),
        }
    }
}

impl Data for String {
    fn write(&self, out: &mut Vec<u8>) {
        write_text(self, out);
    }
    fn read(input: &mut Input<'_>) -> Result<Self> {
        input.text().map(str::to_owned)
    }
}

impl<T: Data> Data for Option<T> {
    fn write(&self, out: &mut Vec<u8>) {
        self.is_some().write(out);
        if let Some(value) = self {
            value.write(out);
        }
    }
    fn read(input: &mut Input<'_>) -> Result<Self> {
        input.read::<bool>()?.then(|| input.read()).transpose()
    }
}

impl<T: Data> Data for Vec<T> {
    fn write(&self, out: &mut Vec<u8>) {
        (self.len() as u32).write(out);
        for value in self {
            value.write(out);
        }
    }
    fn read(input: &mut Input<'_>) -> Result<Self> {
        let length: u32 = input.read()?;
        (0..length).map(|_| input.read()).collect()
    }
}

macro_rules! tuples {
    ($(($($part:ident $place:tt),*))*) => {$(
        impl<$($part: Data),*> Data for ($($part),*) {
            fn write(&self, out: &mut Vec<u8>) {
                $(self.$place.write(out);)*
            }
            fn read(input: &mut Input<'_>) -> Result<Self> {
                Ok(($(input.read::<$part>()?),*))
            }
        }
    )*};
}
tuples! { (A 0, B 1) (A 0, B 1, C 2) }

/// A part of an event that mods can read but not change. It is sent back byte by byte.
#[derive(Clone, Debug)]
pub struct Fixed<T> {
    value: T,
    bytes: Vec<u8>,
}

impl<T> Deref for Fixed<T> {
    type Target = T;

    fn deref(&self) -> &T {
        &self.value
    }
}

impl<T: Data> Data for Fixed<T> {
    fn write(&self, out: &mut Vec<u8>) {
        out.extend(&self.bytes);
    }
    fn read(input: &mut Input<'_>) -> Result<Self> {
        let mut all = *input;
        let value = input.read()?;
        let bytes = all.take(all.left() - input.left())?.to_vec();
        Ok(Self { value, bytes })
    }
}

/// Makes a struct that can be sent and read, one field after the other.
///
/// ```
/// pumpkin_mod_sdk::record! {
///     /// What a counter saves.
///     pub struct Count {
///         pub clicks: u32,
///         pub last: Option<String>,
///     }
/// }
/// ```
#[macro_export]
macro_rules! record {
    ($($(#[$note:meta])* $access:vis struct $name:ident {
        $($(#[$about:meta])* $visible:vis $field:ident: $kind:ty),* $(,)?
    })*) => {$(
        $(#[$note])*
        #[derive(Clone, Debug)]
        $access struct $name {
            $($(#[$about])* $visible $field: $kind,)*
        }

        // There can be no fields.
        #[allow(unused_variables)]
        impl $crate::Data for $name {
            fn write(&self, out: &mut $crate::alloc::vec::Vec<u8>) {
                $($crate::Data::write(&self.$field, out);)*
            }
            fn read(input: &mut $crate::Input<'_>) -> $crate::Result<Self> {
                Ok(Self { $($field: input.read()?,)* })
            }
        }
    )*};
}
