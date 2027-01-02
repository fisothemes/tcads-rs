use std::fmt;
use std::ops::{Range, RangeInclusive};
use tcads_core::{IndexGroup, IndexOffset};

/// What a route covers: one index offset, a range of them, or a whole index group.
///
/// You rarely name this type, because [`route`](super::AdsDeviceRouter::route) converts to it:
///
/// | Address | Covers |
/// |---|---|
/// | `(OVEN, 4)` | The index offset 4 |
/// | `(OVEN, 0..100)` | The index offsets 0 to 99 |
/// | `IndexGroup::new(0x1000)` | Every index offset of this group |
///
/// If several routes cover an index offset, the most exact one that has the operation handles it.
///
/// A range only says where a request can start. A client can still read past the end of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Address {
    pub(super) group: IndexGroup,
    pub(super) offsets: Offsets,
}

/// The index offsets of an [`Address`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Offsets {
    pub(super) start: u32,
    /// The first offset that is not part of it. Larger than `u32` for a range up to `u32::MAX`.
    pub(super) end: u64,
}

impl Offsets {
    pub(super) const ALL: Self = Self {
        start: 0,
        end: 1 << 32,
    };

    pub(super) fn is_empty(&self) -> bool {
        u64::from(self.start) >= self.end
    }

    pub(super) fn is_single(&self) -> bool {
        u64::from(self.start) + 1 == self.end
    }

    pub(super) fn contains(&self, offset: u32) -> bool {
        self.start <= offset && u64::from(offset) < self.end
    }

    pub(super) fn overlaps(&self, other: &Self) -> bool {
        u64::from(self.start) < other.end && u64::from(other.start) < self.end
    }
}

impl From<u32> for Offsets {
    fn from(offset: u32) -> Self {
        (offset..=offset).into()
    }
}

impl From<IndexOffset> for Offsets {
    fn from(offset: IndexOffset) -> Self {
        u32::from(offset).into()
    }
}

impl From<Range<u32>> for Offsets {
    fn from(range: Range<u32>) -> Self {
        Self {
            start: range.start,
            end: range.end.into(),
        }
    }
}

impl From<RangeInclusive<u32>> for Offsets {
    fn from(range: RangeInclusive<u32>) -> Self {
        Self {
            start: *range.start(),
            end: u64::from(*range.end()) + 1,
        }
    }
}

impl<G: Into<IndexGroup>, O: Into<Offsets>> From<(G, O)> for Address {
    fn from((group, offsets): (G, O)) -> Self {
        Self {
            group: group.into(),
            offsets: offsets.into(),
        }
    }
}

impl From<IndexGroup> for Address {
    fn from(group: IndexGroup) -> Self {
        (group, Offsets::ALL).into()
    }
}

impl From<u32> for Address {
    fn from(group: u32) -> Self {
        IndexGroup::new(group).into()
    }
}

impl fmt::Display for Address {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Offsets { start, end } = self.offsets;
        write!(f, "index group {:#x}", u32::from(self.group))?;
        if self.offsets == Offsets::ALL {
            Ok(())
        } else if self.offsets.is_single() {
            write!(f, ", index offset {start:#x}")
        } else {
            write!(f, ", index offsets {start:#x}..{end:#x}")
        }
    }
}
