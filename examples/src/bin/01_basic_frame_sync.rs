//! Example 1: Sending an AMS Frame
//! Run with: `cargo run --bin 01_basic_frame_sync`
//!
//! This example registers a port at the AMS router and prints the frame that the router sends back.
//!
//! ## PREREQUISITE
//!
//! TwinCAT must be running on this computer, in either Config or Run mode.

use tcads::core::{AmsCommand, AmsFrame};
use tcads::io::blocking::TcpAmsStream;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn main() -> Result<()> {
    // Connect to the local AMS Router
    let mut stream = TcpAmsStream::connect("127.0.0.1:48898")?;

    // Construct a raw Port Connect frame
    let port_connect_frame = AmsFrame::new(AmsCommand::PortConnect, [0x00, 0x00]);

    // Write and read directly on the stream
    stream.write_frame(&port_connect_frame)?;
    let response_frame = stream.read_frame()?;

    println!(
        "Received: {:?} -> {:?}",
        response_frame.header().command(),
        response_frame.payload()
    );

    Ok(())
}
