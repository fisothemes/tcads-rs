use super::handler::Endpoint;
use super::{Address, Offsets, Operation, SetupError};
use std::collections::{BTreeMap, HashMap};
use tcads_core::{IndexGroup, IndexOffset};

/// Finds the handler for a request.
#[derive(Default)]
pub struct Table {
    groups: HashMap<IndexGroup, HashMap<Operation, Places>>,
}

/// The handlers for one operation in one index group.
#[derive(Default)]
struct Places {
    single: HashMap<u32, Entry>,
    /// By the first index offset. They do not overlap.
    ranges: BTreeMap<u32, (Offsets, Entry)>,
    all: Option<Entry>,
}

pub struct Entry {
    pub endpoint: Endpoint,
    pub concurrent: bool,
}

/// A handler for one operation, and the addresses that it covers.
#[derive(Clone)]
pub struct Leaf {
    pub address: Address,
    pub operation: Operation,
    pub endpoint: Endpoint,
    pub concurrent: bool,
}

/// Why there is no handler.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Missing {
    Group,
    Offset,
    Operation,
}

impl Table {
    pub fn new(leaves: impl IntoIterator<Item = Leaf>) -> Result<Self, SetupError> {
        let mut table = Self::default();
        for leaf in leaves {
            table.insert(leaf)?;
        }
        Ok(table)
    }

    fn insert(&mut self, leaf: Leaf) -> Result<(), SetupError> {
        let (address, operation) = (leaf.address, leaf.operation);
        let Address { group, offsets } = address;
        if offsets.is_empty() {
            return Err(SetupError::EmptyRange(address));
        }

        let places = self.groups.entry(group).or_default();
        let places = places.entry(operation).or_default();
        if let Some(first) = places.overlapping(&offsets) {
            return Err(SetupError::OverlappingRoutes {
                operation,
                first: (group, first).into(),
                second: address,
            });
        }

        let entry = Entry {
            endpoint: leaf.endpoint,
            concurrent: leaf.concurrent,
        };
        if offsets == Offsets::ALL {
            places.all = Some(entry);
        } else if offsets.is_single() {
            places.single.insert(offsets.start, entry);
        } else {
            places.ranges.insert(offsets.start, (offsets, entry));
        }
        Ok(())
    }

    pub fn find(
        &self,
        operation: Operation,
        group: IndexGroup,
        offset: IndexOffset,
    ) -> Result<&Entry, Missing> {
        let offset = offset.into();
        let operations = self.groups.get(&group).ok_or(Missing::Group)?;
        let found = operations.get(&operation).and_then(|p| p.find(offset));
        found.ok_or_else(
            || match operations.values().any(|p| p.find(offset).is_some()) {
                true => Missing::Operation,
                false => Missing::Offset,
            },
        )
    }
}

impl Places {
    /// A route of the same kind that covers some of `offsets`. Only routes of different kinds can cover
    /// the same offset, because then one of them is more exact.
    fn overlapping(&self, offsets: &Offsets) -> Option<Offsets> {
        if *offsets == Offsets::ALL {
            self.all.as_ref().map(|_| Offsets::ALL)
        } else if offsets.is_single() {
            self.single.get(&offsets.start).map(|_| *offsets)
        } else {
            let mut ranges = self.ranges.values().map(|(other, _)| *other);
            ranges.find(|other| other.overlaps(offsets))
        }
    }

    fn find(&self, offset: u32) -> Option<&Entry> {
        let range = || {
            let (_, (offsets, entry)) = self.ranges.range(..=offset).next_back()?;
            offsets.contains(offset).then_some(entry)
        };
        let single = self.single.get(&offset);
        single.or_else(range).or(self.all.as_ref())
    }
}
