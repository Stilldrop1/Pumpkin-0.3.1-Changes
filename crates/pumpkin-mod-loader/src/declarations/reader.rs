//! Reads the data of a declaration. Numbers are big-endian, and lists and texts start with a length.
use crate::runtime::Status;

const MAX_TEXT_BYTES: usize = 4096;

pub(super) struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    pub(super) const fn new(input: &'a [u8]) -> Self {
        Self(input)
    }

    /// Everything has to be read.
    pub(super) const fn finish(&self) -> Result<(), Status> {
        if self.0.is_empty() {
            Ok(())
        } else {
            Err(Status::Malformed)
        }
    }

    fn take(&mut self, count: usize) -> Result<&'a [u8], Status> {
        let (head, tail) = self.0.split_at_checked(count).ok_or(Status::Malformed)?;
        self.0 = tail;
        Ok(head)
    }

    fn bytes<const N: usize>(&mut self) -> Result<[u8; N], Status> {
        self.take(N)?.try_into().map_err(|_| Status::Malformed)
    }

    pub(super) fn byte(&mut self) -> Result<u8, Status> {
        Ok(u8::from_be_bytes(self.bytes()?))
    }

    pub(super) fn u32(&mut self) -> Result<u32, Status> {
        Ok(u32::from_be_bytes(self.bytes()?))
    }

    pub(super) fn i64(&mut self) -> Result<i64, Status> {
        Ok(i64::from_be_bytes(self.bytes()?))
    }

    pub(super) fn optional_f32(&mut self) -> Result<Option<f32>, Status> {
        let there = self.flag()?;
        there
            .then(|| self.bytes().map(f32::from_be_bytes))
            .transpose()
    }

    pub(super) fn f64(&mut self) -> Result<f64, Status> {
        let value = f64::from_be_bytes(self.bytes()?);
        value.is_finite().then_some(value).ok_or(Status::Malformed)
    }

    pub(super) fn flag(&mut self) -> Result<bool, Status> {
        match self.byte()? {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(Status::Malformed),
        }
    }

    /// Everything that is left.
    pub(super) fn rest(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.0).to_vec()
    }

    pub(super) fn text(&mut self) -> Result<String, Status> {
        let length = self.u32()? as usize;
        if length > MAX_TEXT_BYTES {
            return Err(Status::Limit);
        }
        let text = std::str::from_utf8(self.take(length)?).map_err(|_| Status::Malformed)?;
        Ok(text.to_owned())
    }

    pub(super) fn list<T>(
        &mut self,
        most: usize,
        mut read: impl FnMut(&mut Self) -> Result<T, Status>,
    ) -> Result<Vec<T>, Status> {
        let length = self.u32()? as usize;
        if length > most {
            return Err(Status::Limit);
        }
        (0..length).map(|_| read(self)).collect()
    }
}
