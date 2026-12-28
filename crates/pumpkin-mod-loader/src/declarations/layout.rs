//! The shape of data that a mod saves.
use super::Reader;
use crate::runtime::Status;

pub(super) const MAX_FIELDS: usize = 256;
const MAX_DEPTH: u8 = 8;

/// One part of the data. It is written like the parts of a declaration.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Shape {
    Flag,
    Byte,
    Integer,
    Long,
    Number,
    Text,
    /// The 16 bytes of the id of an entity or player.
    Id,
    /// Either nothing or this.
    Maybe(Box<Self>),
    /// Up to this many of the same fields.
    List(u32, Vec<Self>),
}

impl Shape {
    pub(super) fn read(data: &mut Reader<'_>, depth: u8) -> Result<Self, Status> {
        if depth > MAX_DEPTH {
            return Err(Status::Limit);
        }
        Ok(match data.byte()? {
            0 => Self::Flag,
            1 => Self::Byte,
            2 => Self::Integer,
            3 => Self::Long,
            4 => Self::Number,
            5 => Self::Text,
            6 => Self::Id,
            7 => Self::Maybe(Box::new(Self::read(data, depth + 1)?)),
            8 => {
                let most = data.u32()?;
                let fields = data.list(MAX_FIELDS, |data| Self::read(data, depth + 1))?;
                // Entries without data would let a short text stand for a long list.
                if fields.is_empty() {
                    return Err(Status::Malformed);
                }
                Self::List(most, fields)
            }
            _ => return Err(Status::Malformed),
        })
    }

    /// Whether the data has these fields and nothing else.
    #[must_use]
    pub fn fits(fields: &[Self], data: &[u8]) -> bool {
        let mut data = Reader::new(data);
        fields.iter().all(|field| field.skip(&mut data).is_ok()) && data.finish().is_ok()
    }

    fn skip(&self, data: &mut Reader<'_>) -> Result<(), Status> {
        match self {
            Self::Flag => data.flag().map(drop),
            Self::Byte => data.byte().map(drop),
            Self::Integer => data.u32().map(drop),
            Self::Long => data.i64().map(drop),
            Self::Number => data.f64().map(drop),
            Self::Text => data.text().map(drop),
            Self::Id => (0..2).try_for_each(|_| data.i64().map(drop)),
            Self::Maybe(field) => {
                if data.flag()? {
                    field.skip(data)?;
                }
                Ok(())
            }
            Self::List(most, fields) => {
                let length = data.u32()?;
                if length > *most {
                    return Err(Status::Limit);
                }
                for _ in 0..length {
                    fields.iter().try_for_each(|field| field.skip(data))?;
                }
                Ok(())
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Shape;

    #[test]
    fn data_has_to_fit_its_shape() {
        let list = Shape::List(2, vec![Shape::Byte, Shape::Maybe(Box::new(Shape::Flag))]);
        let shape = [Shape::Text, list];
        let good = [0, 0, 0, 1, b'a', 0, 0, 0, 2, 7, 0, 8, 1, 1];
        assert!(Shape::fits(&shape, &good));
        assert!(!Shape::fits(&shape, &good[..13]), "too short");
        assert!(
            !Shape::fits(&shape, &[&good[..], &[0]].concat()),
            "too long"
        );
        let mut more = good;
        more[8] = 3;
        assert!(!Shape::fits(&shape, &more), "too many");
        let mut flag = good;
        flag[13] = 2;
        assert!(!Shape::fits(&shape, &flag), "not a flag");
    }
}
