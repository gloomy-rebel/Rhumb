//! Reads the parts of the Protocol Buffers format that vector tiles use.

use crate::Error;

/// The value of a field.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Wire<'a> {
    Varint(u64),
    Fixed64([u8; 8]),
    Bytes(&'a [u8]),
    Fixed32([u8; 4]),
}

/// Goes through the fields of a message, or through a list of packed numbers.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Message<'a>(pub &'a [u8]);

fn damaged() -> Error {
    Error::Decode("the tile is damaged".to_owned())
}

impl<'a> Message<'a> {
    /// The number and value of the next field, or `None` at the end.
    pub fn field(&mut self) -> Result<Option<(u64, Wire<'a>)>, Error> {
        let Some(key) = self.varint()? else {
            return Ok(None);
        };
        let value = match key & 7 {
            0 => Wire::Varint(self.varint()?.ok_or_else(damaged)?),
            1 => Wire::Fixed64(self.array()?),
            2 => {
                let length = self.varint()?.ok_or_else(damaged)?;
                Wire::Bytes(self.take(usize::try_from(length).map_err(|_| damaged())?)?)
            }
            5 => Wire::Fixed32(self.array()?),
            _ => return Err(damaged()),
        };
        Ok(Some((key >> 3, value)))
    }

    /// The next number, or `None` at the end.
    pub fn varint(&mut self) -> Result<Option<u64>, Error> {
        if self.0.is_empty() {
            return Ok(None);
        }
        let mut value = 0;
        for (index, byte) in self.0.iter().take(10).enumerate() {
            value |= u64::from(byte & 0x7f) << (7 * index);
            if byte & 0x80 == 0 {
                self.0 = &self.0[index + 1..];
                return Ok(Some(value));
            }
        }
        Err(damaged())
    }

    /// The next number, in the encoding that keeps small negative numbers short.
    pub fn signed(&mut self) -> Result<i64, Error> {
        self.varint()?.map(zigzag).ok_or_else(damaged)
    }

    fn take(&mut self, length: usize) -> Result<&'a [u8], Error> {
        let (taken, rest) = self.0.split_at_checked(length).ok_or_else(damaged)?;
        self.0 = rest;
        Ok(taken)
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N], Error> {
        self.take(N)?.try_into().map_err(|_| damaged())
    }
}

pub(crate) fn zigzag(value: u64) -> i64 {
    (value >> 1) as i64 ^ -((value & 1) as i64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_numbers() {
        let mut list = Message(&[0x01, 0xac, 0x02, 0x03]);
        assert_eq!(list.varint().unwrap(), Some(1));
        assert_eq!(list.varint().unwrap(), Some(300));
        assert_eq!(list.signed().unwrap(), -2);
        assert_eq!(list.varint().unwrap(), None);
        assert!(list.signed().is_err());
    }

    #[test]
    fn rejects_fields_that_end_too_early() {
        assert!(Message(&[0x0a, 0x05, b'a']).field().is_err());
        assert!(Message(&[0x0d, 0x00]).field().is_err());
        assert!(Message(&[0x08]).field().is_err());
        assert!(Message(&[0x80]).varint().is_err());
    }
}
