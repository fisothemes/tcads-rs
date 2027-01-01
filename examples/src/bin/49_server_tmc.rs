//! Example 49: A Server with the Variables of a PLC Project
//! Run with: `cargo run --bin 49_server_tmc -- path/to/Project.tmc`
//!
//! TwinCAT writes a `.tmc` file into the folder of a PLC project each time you build it. This server loads the
//! types and variables from it, so that clients can read and write them as on the PLC. You can use it to try out
//! a client without the PLC.
//!
//! Without a path, it loads the file of the example project in `examples/twincat`. Build the project first.
//! Stop the server with Ctrl+C.
//!
//! All values are 0 at the start, because start values are not loaded. No program runs, so the values only change
//! if a client writes them. The server doesn't send notifications for the variables, and nobody answers calls of
//! methods.
//!
//! ## PREREQUISITE
//!
//! TwinCAT must be running on this computer, in either Config or Run mode.

use std::collections::HashMap;
use std::time::Duration;
use tcads::core::{
    AdsDeviceVersion, AdsReturnCode, AdsState, AdsStringEncoding, AdsSymbolInfo, AdsSymbolSet,
    AdsTmcFile, AdsTypeSet, AdsTypeTarget, IndexGroup, IndexOffset,
};
use tcads::server::devices::blocking::AdsDevice;
use tcads::server::tasks::AdsRequest;

const PORT: u16 = 26779;

/// The file doesn't say for which version of TwinCAT it is. Use `X86_4024` for a PLC with Windows CE.
const TARGET: AdsTypeTarget = AdsTypeTarget::X64_4026;

const EXAMPLE_PROJECT: &str = "examples/twincat/TcAdsExamplesPlcRt/TcAdsExamplesPlcRt.tmc";

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = std::env::args().nth(1);
    let path = path.as_deref().unwrap_or(EXAMPLE_PROJECT);
    let text = std::fs::read_to_string(path).map_err(|error| format!("{path}: {error}"))?;
    let file = AdsTmcFile::parse(&text)?;

    // Clients get only the bytes of these
    for name in file.unknown_types() {
        println!("The file does not describe the type {name}");
    }
    let mut plc = Plc::new(&file)?;

    let server = AdsDevice::bind(PORT, Duration::from_secs(5))?;
    println!(
        "Serving {} variables at {}",
        plc.symbols.len(),
        server.source()
    );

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

type Answer = Result<Vec<u8>, AdsReturnCode>;

struct Plc {
    types: AdsTypeSet,
    symbols: AdsSymbolSet,
    /// A PLC keeps inputs, outputs, `%M`, `RETAIN` and everything else apart.
    areas: HashMap<IndexGroup, Vec<u8>>,
    /// A client can get a number for a name, and use that from then on.
    handles: HashMap<u32, String>,
    last_handle: u32,
}

impl Plc {
    fn new(file: &AdsTmcFile) -> Result<Self, Box<dyn std::error::Error>> {
        let mut types = AdsTypeSet::new(TARGET);
        let mut symbols = AdsSymbolSet::new();
        file.add_symbols(&mut types, &mut symbols)?;

        let areas = [
            IndexGroup::PLC_DATA_BYTES,
            IndexGroup::PLC_MEMORY_BYTES,
            IndexGroup::PLC_RETAIN_BYTES,
            IndexGroup::IO_IMAGE_INPUT_BYTES,
            IndexGroup::IO_IMAGE_OUTPUT_BYTES,
        ];
        let areas = areas.map(|area| (area, vec![0; symbols.memory_size_of(area)]));
        Ok(Self {
            types,
            symbols,
            areas: areas.into(),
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

    /// An unknown handle gives the same error as on a PLC. It tells the client to ask for a new one.
    fn find_handle(&self, handle: IndexOffset) -> Result<AdsSymbolInfo, AdsReturnCode> {
        let name = self.handles.get(&handle.as_u32());
        self.find(name.ok_or(AdsReturnCode::AdsErrDeviceSymbolVersionInvalid)?)
    }

    fn memory_at(
        &mut self,
        group: IndexGroup,
        start: usize,
        length: usize,
    ) -> Result<&mut [u8], AdsReturnCode> {
        let area = self.areas.get_mut(&group);
        area.ok_or(AdsReturnCode::AdsErrDeviceInvalidGrp)?
            .get_mut(start..start.saturating_add(length))
            .ok_or(AdsReturnCode::AdsErrDeviceInvalidOffset)
    }

    /// The byte with a `BIT`, and the value of the bit in it. The index group is one higher than that of the
    /// area, and the index offset is in bits.
    fn bit_at(
        &mut self,
        group: IndexGroup,
        offset: IndexOffset,
    ) -> Result<(&mut u8, u8), AdsReturnCode> {
        let area = group.as_u32().wrapping_sub(1).into();
        let offset = offset.as_u32();
        let memory = self.memory_at(area, offset as usize / 8, 1)?;
        Ok((&mut memory[0], 1 << (offset % 8)))
    }

    fn read_value(&mut self, group: IndexGroup, offset: IndexOffset, length: usize) -> Answer {
        if self.areas.contains_key(&group) {
            let start = offset.as_u32() as usize;
            return Ok(self.memory_at(group, start, length)?.to_vec());
        }
        let (byte, bit) = self.bit_at(group, offset)?;
        Ok(vec![u8::from(*byte & bit != 0)])
    }

    fn write_value(
        &mut self,
        group: IndexGroup,
        offset: IndexOffset,
        data: &[u8],
    ) -> Result<(), AdsReturnCode> {
        if self.areas.contains_key(&group) {
            let start = offset.as_u32() as usize;
            self.memory_at(group, start, data.len())?
                .copy_from_slice(data);
            return Ok(());
        }
        let (byte, bit) = self.bit_at(group, offset)?;
        match data {
            [0] => *byte &= !bit,
            [_] => *byte |= bit,
            _ => return Err(AdsReturnCode::AdsErrDeviceInvalidSize),
        }
        Ok(())
    }

    fn read_symbol(&mut self, symbol: &AdsSymbolInfo) -> Answer {
        let size = symbol.size() as usize;
        self.read_value(symbol.index_group(), symbol.index_offset(), size)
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
                let symbol = self.find_handle(offset)?;
                self.read_symbol(&symbol)
            }
            _ => self.read_value(group, offset, length),
        }
    }

    fn write(
        &mut self,
        group: IndexGroup,
        offset: IndexOffset,
        data: &[u8],
    ) -> Result<(), AdsReturnCode> {
        match group {
            IndexGroup::SYMBOL_RELEASE_HANDLE => {
                let handle = data
                    .try_into()
                    .map_err(|_| AdsReturnCode::AdsErrDeviceInvalidSize)?;
                self.handles.remove(&u32::from_le_bytes(handle));
                Ok(())
            }
            IndexGroup::SYMBOL_VALUE_BY_HANDLE => {
                let symbol = self.find_handle(offset)?;
                if symbol.size() as usize != data.len() {
                    return Err(AdsReturnCode::AdsErrDeviceInvalidSize);
                }
                self.write_value(symbol.index_group(), symbol.index_offset(), data)
            }
            _ => self.write_value(group, offset, data),
        }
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
            IndexGroup::SYMBOL_VALUE_BY_NAME => {
                let symbol = self.find(&name)?;
                self.read_symbol(&symbol)
            }
            IndexGroup::SYMBOL_INFO_BY_NAME_EX => Ok(self.find(&name)?.to_vec(self.encoding())),
            IndexGroup::DATA_TYPE_INFO_BY_NAME_EX => self
                .types
                .get(&name)
                .map(|info| info.to_vec(self.encoding()))
                .ok_or(AdsReturnCode::AdsErrDeviceSymbolNotFound),
            _ => Err(AdsReturnCode::AdsErrDeviceInvalidGrp),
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
