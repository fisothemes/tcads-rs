//! Sizes while compiling, for 4-byte and 8-byte pointers at once.
//!
//! The derive macro uses this to check `size = ...`. The formatter works out the sizes again, by the
//! same rules, when the program runs.

/// Size and alignment of a type, for a PLC with 4-byte and with 8-byte pointers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Layout {
    size: [u32; 2],
    align: [u32; 2],
    is_bit: bool,
    /// Of an interface: itself. Of a function block: those that it has a pointer for.
    interfaces: Interfaces,
}

/// Names of interfaces, as hashes because a constant cannot have a list of any length.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Interfaces {
    hashes: [u64; Self::MAX],
    count: usize,
}

impl Interfaces {
    const MAX: usize = 16;
    const NONE: Self = Self {
        hashes: [0; Self::MAX],
        count: 0,
    };

    const fn has(&self, hash: u64) -> bool {
        let mut i = 0;
        while i < self.count {
            if self.hashes[i] == hash {
                return true;
            }
            i += 1;
        }
        false
    }

    const fn add(&mut self, hash: u64) {
        self.hashes[self.count] = hash;
        self.count += 1;
    }
}

impl Layout {
    pub const POINTER: Self = Self {
        size: [4, 8],
        align: [4, 8],
        is_bit: false,
        interfaces: Interfaces::NONE,
    };
    pub const BIT: Self = Self {
        size: [1, 1],
        align: [1, 1],
        is_bit: true,
        interfaces: Interfaces::NONE,
    };

    pub const fn new(size: u32, align: u32) -> Self {
        Self {
            size: [size; 2],
            align: [align; 2],
            is_bit: false,
            interfaces: Interfaces::NONE,
        }
    }

    /// An interface. Upper and lower case of `name` are the same, as in a PLC.
    pub const fn interface(name: &str) -> Self {
        // FNV-1a
        let bytes = name.as_bytes();
        let mut hash = 0xcbf2_9ce4_8422_2325_u64;
        let mut i = 0;
        while i < bytes.len() {
            hash ^= bytes[i].to_ascii_uppercase() as u64;
            hash = hash.wrapping_mul(0x0100_0000_01b3);
            i += 1;
        }
        let mut layout = Self::POINTER;
        layout.interfaces.add(hash);
        layout
    }

    pub const fn array(item: Option<Self>, length: u64) -> Option<Self> {
        let Some(item) = item else { return None };
        Some(Self {
            size: [
                to_u32(item.size[0] as u64 * length),
                to_u32(item.size[1] as u64 * length),
            ],
            align: item.align,
            is_bit: false,
            interfaces: Interfaces::NONE,
        })
    }

    pub(crate) const fn size_for(&self, pointer_size: u8) -> u32 {
        self.size[if pointer_size == 4 { 0 } else { 1 }]
    }

    /// Stops the compiler if the type has another size.
    pub const fn expect(layout: Option<Self>, small: u32, large: u32) {
        let Some(layout) = layout else {
            panic!("the size of a field is not known while compiling")
        };
        assert!(
            layout.size[0] == small,
            "the type has another size on a PLC with 4-byte pointers"
        );
        assert!(
            layout.size[1] == large,
            "the type has another size on a PLC with 8-byte pointers"
        );
    }
}

/// Adds up the fields of a struct, union or function block.
#[derive(Debug, Clone, Copy)]
pub struct StructLayout {
    bits: [u64; 2],
    align: [u32; 2],
    pack: u32,
    is_union: bool,
    is_known: bool,
    interfaces: Interfaces,
}

impl StructLayout {
    pub const fn structure(pack: u32) -> Self {
        Self {
            bits: [0; 2],
            align: [1; 2],
            pack: max(pack, 1),
            is_union: false,
            is_known: true,
            interfaces: Interfaces::NONE,
        }
    }

    pub const fn union(pack: u32) -> Self {
        let mut layout = Self::structure(pack);
        layout.is_union = true;
        layout
    }

    /// A function block starts with a pointer.
    pub const fn function_block(pack: u32) -> Self {
        let mut layout = Self::structure(pack);
        layout.bits = [32, 64];
        layout.align = [4, 8];
        layout
    }

    pub const fn extends(mut self, base: Option<Layout>) -> Self {
        let Some(base) = base else {
            self.is_known = false;
            return self;
        };
        let mut i = 0;
        while i < 2 {
            self.bits[i] = base.size[i] as u64 * 8;
            self.align[i] = max(self.align[i], base.align[i]);
            i += 1;
        }
        self.interfaces = base.interfaces;
        self
    }

    /// Adds a pointer for the interface, unless the base already has it.
    pub const fn implements(mut self, interface: Option<Layout>) -> Self {
        let Some(layout) = interface else {
            self.is_known = false;
            return self;
        };
        if layout.interfaces.count != 1 || self.interfaces.count == Interfaces::MAX {
            self.is_known = false;
            return self;
        }
        let hash = layout.interfaces.hashes[0];
        if self.interfaces.has(hash) {
            return self;
        }
        self.interfaces.add(hash);
        self.field(interface)
    }

    pub const fn field(mut self, field: Option<Layout>) -> Self {
        let Some(field) = field else {
            self.is_known = false;
            return self;
        };
        let mut i = 0;
        while i < 2 {
            let start = if self.is_union { 0 } else { self.bits[i] };
            let end = if field.is_bit {
                start + 1
            } else {
                let align = min(field.align[i], self.pack);
                self.align[i] = max(self.align[i], align);
                (start.div_ceil(8).next_multiple_of(align as u64) + field.size[i] as u64) * 8
            };
            if end > self.bits[i] {
                self.bits[i] = end;
            }
            i += 1;
        }
        self
    }

    pub const fn finish(self) -> Option<Layout> {
        if !self.is_known {
            return None;
        }
        Some(Layout {
            size: [self.size(0), self.size(1)],
            align: self.align,
            is_bit: false,
            interfaces: self.interfaces,
        })
    }

    const fn size(&self, i: usize) -> u32 {
        to_u32(
            self.bits[i]
                .div_ceil(8)
                .next_multiple_of(self.align[i] as u64),
        )
    }
}

const fn to_u32(size: u64) -> u32 {
    assert!(size <= u32::MAX as u64, "the type is too large");
    size as u32
}

const fn max(a: u32, b: u32) -> u32 {
    if a > b { a } else { b }
}

const fn min(a: u32, b: u32) -> u32 {
    if a < b { a } else { b }
}
