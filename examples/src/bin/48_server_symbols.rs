//! Example 48: A Server with PLC Variables
//! Run with: `cargo run --bin 48_server_symbols`
//!
//! This server has variables that clients can list, read and write by name, as in a PLC:
//!
//! | Variable       | Type                       | Value                                        |
//! |----------------|----------------------------|----------------------------------------------|
//! | `GVL.nCount`   | `DINT`                     | How many read requests the server received   |
//! | `GVL.arMotors` | `ARRAY [1..2] OF ST_Motor` | Two motors with the names `left` and `right` |
//!
//! Clients can also use a part of a variable, such as `GVL.arMotors[2].fSpeed`. This works with `AdsRuntime` and
//! with Beckhoff's .NET library. Stop the server with Ctrl+C.
//!
//! The server doesn't send notifications for these variables, and it has no methods.
//!
//! ## PREREQUISITE
//!
//! TwinCAT must be running on this computer, in either Config or Run mode.

use std::collections::HashMap;
use std::time::Duration;
use tcads::core::{
    AdsDeviceVersion, AdsReturnCode, AdsState, AdsStringEncoding, AdsSymbolInfo, AdsSymbolSet,
    AdsTypeSet, AdsTypeTarget, IndexGroup, IndexOffset,
};
use tcads::derive::AdsType;
use tcads::serde::{AdsTypeCache, Serialize, TypeProvider};
use tcads::server::devices::blocking::AdsDevice;
use tcads::server::tasks::AdsRequest;

const PORT: u16 = 26778;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let motor = |speed, name: &str| Motor {
        running: true,
        speed,
        name: name.into(),
    };
    let mut plc = Plc::new(&Globals {
        count: 0,
        motors: [motor(1.5, "left"), motor(-1.5, "right")],
    })?;

    let server = AdsDevice::bind(PORT, Duration::from_secs(5))?;
    println!("Serving at {}", server.source());
    for symbol in plc.symbols.iter() {
        println!("  {}: {}", symbol.name(), symbol.type_name());
    }

    // `AdsRuntime` subscribes to the symbol version, to know when the variables change. Here they never do,
    // so it only gets the current version.
    let mut subscribers = Vec::new();

    for request in server.incoming() {
        match request {
            AdsRequest::ReadDeviceInfo(responder) => {
                responder.ok(AdsDeviceVersion::new(3, 1, 4026), "Rust PLC")?
            }
            AdsRequest::ReadState(responder) => responder.ok(AdsState::Run, 0)?,

            AdsRequest::Read {
                index_group,
                index_offset,
                length,
                responder,
            } => {
                plc.count();
                let length = length as usize;
                match shorten(plc.read(index_group, index_offset, length), length) {
                    Ok(data) => responder.ok(data)?,
                    Err(code) => responder.err(code)?,
                }
            }
            AdsRequest::Write {
                index_group,
                index_offset,
                data,
                responder,
            } => match plc.write(index_group, index_offset, &data) {
                Ok(()) => responder.ok()?,
                Err(code) => responder.err(code)?,
            },
            AdsRequest::ReadWrite {
                index_group,
                read_length,
                data,
                responder,
                ..
            } => match shorten(plc.read_write(index_group, &data), read_length as usize) {
                Ok(data) => responder.ok(data)?,
                Err(code) => responder.err(code)?,
            },
            AdsRequest::AddNotification {
                index_group: IndexGroup::SYMBOL_VERSION,
                responder,
                ..
            } => {
                let subscriber = responder.ok()?;
                if subscriber.notify([1]).is_ok() {
                    subscribers.push(subscriber);
                }
            }

            // Sum commands are several requests in one
            AdsRequest::SumRead { items, responder } => {
                let answers = items.iter().map(|item| {
                    let length = item.length() as usize;
                    let answer = plc.read(item.index_group(), item.index_offset(), length);
                    shorten(answer, length)
                });
                responder.ok(answers.collect::<Vec<_>>())?
            }
            AdsRequest::SumWrite { items, responder } => {
                let answers = items
                    .iter()
                    .map(|item| plc.write(item.index_group(), item.index_offset(), item.data()));
                responder.ok(answers.collect::<Vec<_>>())?
            }
            AdsRequest::SumReadWrite { items, responder } => {
                let answers = items.iter().map(|item| {
                    let answer = plc.read_write(item.index_group(), item.write_data());
                    shorten(answer, item.read_length() as usize)
                });
                responder.ok(answers.collect::<Vec<_>>())?
            }

            // Requests without an answer get the error `AdsErrDeviceSrvNotSupp`.
            _ => {}
        }
    }

    Ok(())
}

#[derive(AdsType, Serialize)]
#[ads_type(name = "ST_Motor")]
struct Motor {
    #[ads_type(name = "bRunning")]
    running: bool,
    #[ads_type(name = "fSpeed")]
    speed: f64,
    #[ads_type(name = "sName", string = 20)]
    name: String,
}

/// Each field becomes a variable.
#[derive(AdsType, Serialize)]
#[ads_type(name = "GVL")]
struct Globals {
    #[ads_type(name = "nCount")]
    count: i32,
    #[ads_type(name = "arMotors", bounds = 1..=2)]
    motors: [Motor; 2],
}

type Answer = Result<Vec<u8>, AdsReturnCode>;

struct Plc {
    types: AdsTypeSet,
    symbols: AdsSymbolSet,
    memory: Vec<u8>,
    /// A client can get a number for a name, and use that from then on.
    handles: HashMap<u32, String>,
    last_handle: u32,
}

impl Plc {
    fn new(globals: &Globals) -> Result<Self, Box<dyn std::error::Error>> {
        let target = AdsTypeTarget::X64_4026;
        let mut types = AdsTypeSet::new(target);
        let mut symbols = AdsSymbolSet::new();
        symbols.add_list::<Globals>(&mut types, "GVL")?;

        // The variables are placed like the fields, so the bytes of the struct are the memory
        let mut cache = AdsTypeCache::new(target.pointer_size());
        let mut with_list = types.clone();
        with_list.add::<Globals>()?;
        cache.insert_all(with_list);
        let info = cache.get_type_info("GVL").ok_or("no GVL")?;
        let mut memory = tcads::serde::to_vec(globals, info, &cache)?;
        memory.resize(symbols.memory_size(), 0);

        Ok(Self {
            types,
            symbols,
            memory,
            handles: HashMap::new(),
            last_handle: 0,
        })
    }

    /// How a client expects names and comments. `upload_info` tells it.
    fn encoding(&self) -> AdsStringEncoding {
        self.types.target().encoding()
    }

    fn find(&self, name: &str) -> Result<AdsSymbolInfo, AdsReturnCode> {
        self.symbols
            .find(&self.types, name)
            .ok_or(AdsReturnCode::AdsErrDeviceSymbolNotFound)
    }

    /// The part of the memory that belongs to a variable. This server has no variables with BIT fields,
    /// which would need more work.
    fn memory_of(&mut self, name: &str) -> Result<&mut [u8], AdsReturnCode> {
        let symbol = self.find(name)?;
        let start = symbol.index_offset();
        self.memory_at(start, symbol.size() as usize)
    }

    fn memory_at(&mut self, start: IndexOffset, length: usize) -> Result<&mut [u8], AdsReturnCode> {
        let start = start.as_u32() as usize;
        self.memory
            .get_mut(start..start.saturating_add(length))
            .ok_or(AdsReturnCode::AdsErrDeviceInvalidOffset)
    }

    /// An unknown handle gives the same error as on a PLC. It tells the client to ask for a new one.
    fn name_of(&self, handle: IndexOffset) -> Result<String, AdsReturnCode> {
        self.handles
            .get(&handle.as_u32())
            .cloned()
            .ok_or(AdsReturnCode::AdsErrDeviceSymbolVersionInvalid)
    }

    fn read(&mut self, group: IndexGroup, offset: IndexOffset, length: usize) -> Answer {
        match group {
            // What a client asks first: how many variables and types there are
            IndexGroup::SYMBOL_UPLOAD_INFO | IndexGroup::SYMBOL_UPLOAD_INFO2 => {
                Ok(self.symbols.upload_info(&self.types).to_bytes().to_vec())
            }
            IndexGroup::SYMBOL_UPLOAD => Ok(self.symbols.to_vec(self.encoding())),
            IndexGroup::DATA_TYPE_UPLOAD => Ok(self.types.to_vec()),
            // This number has to change if the variables change. They never do here.
            IndexGroup::SYMBOL_VERSION => Ok(vec![1]),
            IndexGroup::SYMBOL_VALUE_BY_HANDLE => {
                let name = self.name_of(offset)?;
                Ok(self.memory_of(&name)?.to_vec())
            }
            IndexGroup::PLC_DATA_BYTES => Ok(self.memory_at(offset, length)?.to_vec()),
            _ => Err(AdsReturnCode::AdsErrDeviceInvalidGrp),
        }
    }

    fn write(
        &mut self,
        group: IndexGroup,
        offset: IndexOffset,
        data: &[u8],
    ) -> Result<(), AdsReturnCode> {
        let memory = match group {
            IndexGroup::SYMBOL_RELEASE_HANDLE => {
                let handle = data
                    .try_into()
                    .map_err(|_| AdsReturnCode::AdsErrDeviceInvalidSize)?;
                self.handles.remove(&u32::from_le_bytes(handle));
                return Ok(());
            }
            IndexGroup::SYMBOL_VALUE_BY_HANDLE => {
                let name = self.name_of(offset)?;
                self.memory_of(&name)?
            }
            IndexGroup::PLC_DATA_BYTES => self.memory_at(offset, data.len())?,
            _ => return Err(AdsReturnCode::AdsErrDeviceInvalidGrp),
        };
        if memory.len() != data.len() {
            return Err(AdsReturnCode::AdsErrDeviceInvalidSize);
        }
        memory.copy_from_slice(data);
        Ok(())
    }

    /// Here, the data is a name.
    fn read_write(&mut self, group: IndexGroup, data: &[u8]) -> Answer {
        let name = data.split(|byte| *byte == 0).next().unwrap_or_default();
        let name = String::from_utf8_lossy(name).into_owned();
        match group {
            IndexGroup::SYMBOL_HANDLE_BY_NAME => {
                self.find(&name)?;
                self.last_handle += 1;
                self.handles.insert(self.last_handle, name);
                Ok(self.last_handle.to_le_bytes().to_vec())
            }
            IndexGroup::SYMBOL_VALUE_BY_NAME => Ok(self.memory_of(&name)?.to_vec()),
            IndexGroup::SYMBOL_INFO_BY_NAME_EX => Ok(self.find(&name)?.to_vec(self.encoding())),
            IndexGroup::DATA_TYPE_INFO_BY_NAME_EX => self
                .types
                .get(&name)
                .map(|info| info.to_vec(self.encoding()))
                .ok_or(AdsReturnCode::AdsErrDeviceSymbolNotFound),
            _ => Err(AdsReturnCode::AdsErrDeviceInvalidGrp),
        }
    }

    fn count(&mut self) {
        if let Ok(memory) = self.memory_of("GVL.nCount")
            && let Ok(bytes) = <[u8; 4]>::try_from(&*memory)
        {
            let count = i32::from_le_bytes(bytes).wrapping_add(1);
            memory.copy_from_slice(&count.to_le_bytes());
        }
    }
}

/// A client can ask for fewer bytes than there are.
fn shorten(answer: Answer, length: usize) -> Answer {
    answer.map(|mut data| {
        data.truncate(length);
        data
    })
}
