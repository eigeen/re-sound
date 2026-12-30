use super::{Bkhd, BnkError, Result};

/// Layouts observed in little-endian banks. Bytes beyond the fixed BKHD may be padding.
pub(super) struct Layout {
    pub header_size: usize,
    pub loop_property: u8,
}

impl Layout {
    pub fn for_version(version: u32) -> Option<Self> {
        let header_size = match version {
            140 => 20,
            145 => 40,
            _ => return None,
        };
        Some(Self {
            header_size,
            loop_property: 0x54,
        })
    }
    pub fn alignment(header: &Bkhd) -> Result<usize> {
        if Self::for_version(header.version).is_none() {
            return Err(BnkError::Invalid(
                "unknown bank layout: supply explicit alignment",
            ));
        }
        let n = header
            .unknown
            .get(4..6)
            .map(|b| u16::from_le_bytes([b[0], b[1]]) as usize)
            .unwrap_or(0);
        match n {
            0 => Ok(16),
            _ if n.is_power_of_two() => Ok(n),
            _ => Err(BnkError::Invalid("invalid BKHD alignment")),
        }
    }
}
