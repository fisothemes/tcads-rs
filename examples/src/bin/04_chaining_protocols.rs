//! Example 4: Several Requests on One Connection
//! Run with: `cargo run --bin 04_chaining_protocols`
//!
//! This example asks the router for an address and its AMS Net ID. Then it asks the System Service
//! (Port 10000) for its name and version.
//!
//! ## PREREQUISITE
//!
//! TwinCAT must be running on this computer, in either Config or Run mode.

use tcads::core::protocol::{
    AdsReadDeviceInfoRequest, AdsReadDeviceInfoResponse, GetLocalNetIdRequest,
    GetLocalNetIdResponse, PortConnectRequest, PortConnectResponse,
};
use tcads::core::{AmsAddr, InvokeId};
use tcads::io::blocking::TcpAmsStream;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn main() -> Result<()> {
    let mut stream = TcpAmsStream::connect("127.0.0.1:48898")?;

    // 1. Request a source AMS Address from the router
    stream.write_frame(&PortConnectRequest::default().into_frame())?;
    let port_resp = PortConnectResponse::try_from(&stream.read_frame()?)?;
    let source = *port_resp.addr();

    // 2. Ask the router for its Local Net ID
    stream.write_frame(&GetLocalNetIdRequest.into())?;
    let netid_resp = GetLocalNetIdResponse::try_from(&stream.read_frame()?)?;
    let local_net_id = netid_resp.net_id();

    // 3. Read the name and version of the System Service (Port 10000)
    //    For the PLC, use port 851
    let target = AmsAddr::new(local_net_id, 10000);
    let device_info_req = AdsReadDeviceInfoRequest::new(target, source, InvokeId::default());

    stream.write_frame(&device_info_req.into_frame())?;
    let info_resp = AdsReadDeviceInfoResponse::try_from(&stream.read_frame()?)?;

    println!("Name: {}", info_resp.device_name());
    println!("Version: {}", info_resp.version());

    Ok(())
}
