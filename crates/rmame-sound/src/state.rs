//! Fixed-width, little-endian chip snapshots. The caller owns the ROM set and
//! machine identity. A chip records its playback configuration and mutable state
//! only. A tag identifies the format revision, followed by a trailing CRC-32.

use rmame_core::{CoreError, crc32_ieee};

pub(super) fn invalid() -> CoreError {
    CoreError::InvalidState("invalid or incompatible sound chip snapshot".into())
}

pub(super) trait Binary {
    fn encode(&self, out: &mut Vec<u8>);
    fn decode(&mut self, data: &mut &[u8]) -> Result<(), CoreError>;
}

macro_rules! number {
    ($($ty:ty),*) => {$(
        impl Binary for $ty {
            fn encode(&self, out: &mut Vec<u8>) {
                out.extend_from_slice(&self.to_le_bytes());
            }

            fn decode(&mut self, data: &mut &[u8]) -> Result<(), CoreError> {
                let (raw, rest) = data.split_first_chunk().ok_or_else(invalid)?;
                *self = Self::from_le_bytes(*raw);
                *data = rest;
                Ok(())
            }
        }
    )*};
}
number!(u8, u16, u32, u64, i16, i32, i64, f32);

impl Binary for usize {
    fn encode(&self, out: &mut Vec<u8>) {
        (*self as u64).encode(out);
    }
    fn decode(&mut self, data: &mut &[u8]) -> Result<(), CoreError> {
        let mut n = 0u64;
        n.decode(data)?;
        *self = n.try_into().map_err(|_| invalid())?;
        Ok(())
    }
}

impl Binary for bool {
    fn encode(&self, out: &mut Vec<u8>) {
        out.push(*self as u8);
    }
    fn decode(&mut self, data: &mut &[u8]) -> Result<(), CoreError> {
        let mut byte = 0u8;
        byte.decode(data)?;
        *self = match byte {
            0 => false,
            1 => true,
            _ => return Err(invalid()),
        };
        Ok(())
    }
}

impl<T: Binary, const N: usize> Binary for [T; N] {
    fn encode(&self, out: &mut Vec<u8>) {
        for item in self {
            item.encode(out);
        }
    }
    fn decode(&mut self, data: &mut &[u8]) -> Result<(), CoreError> {
        for item in self {
            item.decode(data)?;
        }
        Ok(())
    }
}

// Keep read and write order in one place. Do not serialize struct padding,
// native-size indexes, or Rust enum layouts.
macro_rules! fields {
    ($ty:ty $([$($generic:tt)+])?, $($field:ident),+ $(,)?) => {
        impl $(<$($generic)+>)? $crate::state::Binary for $ty {
            fn encode(&self, out: &mut Vec<u8>) {
                $( $crate::state::Binary::encode(&self.$field, out); )+
            }
            fn decode(&mut self, data: &mut &[u8]) -> Result<(), rmame_core::CoreError> {
                $( $crate::state::Binary::decode(&mut self.$field, data)?; )+
                Ok(())
            }
        }
    };
}
pub(super) use fields;

pub(super) trait Chip: Binary + Clone {
    const TAG: [u8; 4];
    fn config(&self) -> [u64; 3];
    fn valid(&self) -> bool;
    /// Rebuilds what follows from the decoded fields.
    fn restored(&mut self) {}
    /// Reads the fields of a snapshot that has another tag.
    fn upgrade(&mut self, _tag: [u8; 4], _data: &mut &[u8]) -> Result<(), CoreError> {
        Err(invalid())
    }
}

pub(super) fn save<T: Chip>(chip: &T, out: &mut Vec<u8>) {
    let start = out.len();
    out.extend(T::TAG);
    chip.config().encode(out);
    chip.encode(out);
    crc32_ieee(&out[start..]).encode(out);
}

pub(super) fn load<T: Chip>(chip: &mut T, data: &mut &[u8]) -> Result<(), CoreError> {
    // Immutable ROM slices are shared. No field in the input controls an
    // allocation or loop bound. Commit state and cursor together only on success.
    let (&tag, mut input) = data.split_first_chunk().ok_or_else(invalid)?;
    let mut config = [0u64; 3];
    config.decode(&mut input)?;
    if config != chip.config() {
        return Err(invalid());
    }
    let mut next = chip.clone();
    if tag == T::TAG {
        next.decode(&mut input)?;
    } else {
        next.upgrade(tag, &mut input)?;
    }
    let payload_len = data.len() - input.len();
    let mut expected = 0u32;
    expected.decode(&mut input)?;
    if crc32_ieee(&data[..payload_len]) != expected || !next.valid() {
        return Err(invalid());
    }
    next.restored();
    *chip = next;
    *data = input;
    Ok(())
}
