//! Example 3: Creating and Parsing Frames
//! Run with: `cargo run --bin 03_protocol_structs`
//!
//! This example sends the same request as example 1, but with `PortConnectRequest` and
//! `PortConnectResponse` instead of raw bytes. It prints the address that the router gives it.
//!
//! ## PREREQUISITE
//!
//! TwinCAT must be running on this computer, in either Config or Run mode.

use tcads::core::protocol::{PortConnectRequest, PortConnectResponse};
use tcads::io::blocking::TcpAmsStream;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn main() -> Result<()> {
    let mut stream = TcpAmsStream::connect("127.0.0.1:48898")?;

    println!("Successfully connected!");

    // 1. Use the typed request builder
    let request = PortConnectRequest::default();
    stream.write_frame(&request.into_frame())?;

    let response_frame = stream.read_frame()?;

    // 2. Parse the raw frame into a strongly typed response
    let response = PortConnectResponse::try_from(&response_frame)?;

    println!("Router assigned us AMS Address: {}", response.addr());

    Ok(())
}
