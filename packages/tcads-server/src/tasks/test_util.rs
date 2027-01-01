//! What the tests of this module share: a connection without a router, and the frames that clients
//! and the server send over it.

use super::outgoing::{Ready, to_frames};
use super::{AdsRequest, Outgoing, Registry, dispatch::dispatch};
use std::borrow::Borrow;
use std::cell::RefCell;
use std::ops::ControlFlow;
use std::sync::mpsc::{Receiver, channel};
use tcads_core::protocol::{
    AdsAddDeviceNotificationRequest, AdsDeviceNotification, AdsReadRequest,
    AdsReadWriteRequestOwned,
};
use tcads_core::{
    AdsHeader, AdsNotificationAttrib, AdsReturnCode, AdsTransMode, AmsAddr, AmsFrame, IndexGroup,
    InvokeId,
};

/// The address of a client.
pub fn client(port: u16) -> AmsAddr {
    AmsAddr::new([1, 2, 3, 4, 1, 1], port)
}

/// The address of the server.
pub fn server() -> AmsAddr {
    AmsAddr::new([5, 6, 7, 8, 1, 1], 26777)
}

/// A server's side of a connection. What it sends waits in a queue, as if the writer was slow.
pub struct Connection {
    pub registry: Registry,
    pub queue: Receiver<Outgoing>,
}

impl Connection {
    pub fn new() -> Self {
        let (tx, queue) = channel();
        let registry = Registry::new(tx);
        Self { registry, queue }
    }

    /// Handles a frame from the router. Returns what the user of the server receives.
    pub fn receive(&self, frame: &AmsFrame) -> Vec<AdsRequest> {
        let requests = RefCell::new(Vec::new());
        let flow = dispatch(frame, &self.registry, |request| {
            requests.borrow_mut().push(request);
            Ok(())
        });
        assert_eq!(flow.unwrap(), ControlFlow::Continue(()));
        requests.into_inner()
    }

    /// Handles a frame that the user receives as exactly one request.
    pub fn request(&self, frame: &AmsFrame) -> AdsRequest {
        let mut requests = self.receive(frame);
        assert_eq!(requests.len(), 1, "{requests:?}");
        requests.remove(0)
    }

    /// Subscribes as `client`, and accepts.
    pub fn subscribe(&self, client: AmsAddr) -> super::Notifier {
        match self.request(&add_notification(client, 1)) {
            AdsRequest::AddNotification { responder, .. } => {
                let notifier = responder.ok().unwrap();
                self.sent();
                notifier
            }
            request => panic!("unexpected {request:?}"),
        }
    }

    /// Everything the server sent since the last call.
    pub fn sent(&self) -> Vec<AmsFrame> {
        frames(&to_frames(self.queue.try_iter()))
    }

    /// The only frame the server sent since the last call.
    pub fn answer(&self) -> AmsFrame {
        let mut sent = self.sent();
        assert_eq!(sent.len(), 1, "{sent:?}");
        sent.remove(0)
    }

    /// Checks that the server only sent this error, to `client` and with this invoke ID.
    pub fn assert_refused(&self, client: AmsAddr, invoke_id: InvokeId, code: AdsReturnCode) {
        let frame = self.answer();
        let header = header(&frame);
        assert_eq!((*header.target(), *header.source()), (client, server()));
        assert_eq!((header.invoke_id(), result(&frame)), (invoke_id, code));
        assert!(header.state_flags().is_response());
    }
}

pub fn frames(ready: &[Ready]) -> Vec<AmsFrame> {
    ready
        .iter()
        .map(|frame| Borrow::<AmsFrame>::borrow(frame).clone())
        .collect()
}

pub fn header(frame: &AmsFrame) -> AdsHeader {
    AdsHeader::parse_prefix(frame.payload()).unwrap().0
}

/// The result of a response. It is in the data, or in the header if there is no data.
pub fn result(frame: &AmsFrame) -> AdsReturnCode {
    let (header, data) = AdsHeader::parse_prefix(frame.payload()).unwrap();
    match data.first_chunk::<4>() {
        Some(code) => {
            assert_eq!(header.error_code(), AdsReturnCode::Ok);
            AdsReturnCode::from(u32::from_le_bytes(*code))
        }
        None => header.error_code(),
    }
}

/// The client, and the handle and data of each sample in a notification frame.
pub fn samples(frame: &AmsFrame) -> (AmsAddr, Vec<(u32, Vec<u8>)>) {
    let notification = AdsDeviceNotification::try_from(frame).unwrap();
    let samples = notification
        .iter_samples()
        .map(|(_, sample)| (sample.handle().as_u32(), sample.data().to_vec()))
        .collect();
    (*notification.header().target(), samples)
}

pub fn read(client: AmsAddr, invoke_id: InvokeId, length: u32) -> AmsFrame {
    AdsReadRequest::new(server(), client, invoke_id, 1.into(), 2.into(), length).into_frame()
}

pub fn add_notification(client: AmsAddr, invoke_id: InvokeId) -> AmsFrame {
    let cycle = std::time::Duration::from_millis(10);
    let attributes = AdsNotificationAttrib::new(4, AdsTransMode::ServerOnChange, cycle, cycle);
    AdsAddDeviceNotificationRequest::new(
        server(),
        client,
        invoke_id,
        1.into(),
        2.into(),
        attributes,
    )
    .into_frame()
}

/// A sum command with `count` items.
pub fn sum(group: IndexGroup, count: u32, data: &[u8]) -> AmsFrame {
    let (server, client) = (server(), client(1));
    AdsReadWriteRequestOwned::new(server, client, 1, group, count.into(), 1024, data).into_frame()
}
