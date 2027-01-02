use super::handler::{Answer, Endpoint, catch_panic};
use super::serve::Subscriptions;
use super::subscribe::Feed;
use super::table::{Missing, Table};
use super::types::Types;
use super::{Operation, Request, Response};
use crate::tasks::AdsRequest;
use crate::tasks::responder::Responder;
use std::future::ready;
use std::sync::Arc;
use tcads_core::{
    AdsDeviceVersion, AdsNotificationAttrib, AdsReturnCode, AdsState, AmsAddr, IndexGroup,
    IndexOffset,
};

/// A checked router. Turns each request into calls of handlers, and answers it.
pub struct App {
    /// Takes every request. It has the layers of the whole router.
    pub endpoint: Endpoint,
    pub table: Arc<Table>,
    pub types: Arc<Types>,
}

/// What a router has besides its routes.
pub struct Device {
    pub name: String,
    pub version: AdsDeviceVersion,
    pub read_state: Option<Endpoint>,
    pub write_control: Option<Endpoint>,
}

/// Calls the right handler for any request, without the layers of the whole router.
pub fn dispatch(device: Device, table: Arc<Table>) -> Endpoint {
    Arc::new(move |request| {
        let answer = match request.operation {
            Operation::ReadDeviceInfo => {
                Ok(Response::DeviceInfo(device.version, device.name.clone()))
            }
            Operation::ReadState => match &device.read_state {
                Some(endpoint) => return endpoint(request),
                None => Ok(Response::State(AdsState::Run, 0)),
            },
            Operation::WriteControl => match &device.write_control {
                Some(endpoint) => return endpoint(request),
                None => Err(AdsReturnCode::AdsErrDeviceSrvNotSupp),
            },
            _ => return table.call(request),
        };
        Box::pin(ready(answer))
    })
}

impl Table {
    /// Calls the handler for the address of a request.
    pub fn call(&self, request: Request) -> super::handler::Running {
        let found = request
            .address
            .ok_or(Missing::Operation)
            .and_then(|(group, offset)| self.find(request.operation, group, offset));
        let code = match found {
            Ok(entry) => return (entry.endpoint)(request),
            // A PLC has a different error for this in a sum read.
            Err(Missing::Group) if request.is_in_sum_read => AdsReturnCode::AdsErrDeviceInvalidGrp,
            Err(Missing::Group | Missing::Operation) => AdsReturnCode::AdsErrDeviceSrvNotSupp,
            Err(Missing::Offset) => AdsReturnCode::AdsErrDeviceInvalidOffset,
        };
        Box::pin(ready(Err(code)))
    }
}

/// Who sent a request, and to whom.
#[derive(Clone, Copy)]
struct Caller {
    client: AmsAddr,
    server: AmsAddr,
}

impl Caller {
    fn of<T>(responder: &Responder<T>) -> Self {
        Self {
            client: responder.target(),
            server: responder.source(),
        }
    }
}

type At = (IndexGroup, IndexOffset);

impl App {
    /// Whether the route of this request has [`Route::concurrent`](super::Route::concurrent).
    pub fn is_concurrent(&self, request: &AdsRequest) -> bool {
        let (operation, group, offset) = match request {
            AdsRequest::Read {
                index_group,
                index_offset,
                ..
            } => (Operation::Read, index_group, index_offset),
            AdsRequest::Write {
                index_group,
                index_offset,
                ..
            } => (Operation::Write, index_group, index_offset),
            AdsRequest::ReadWrite {
                index_group,
                index_offset,
                ..
            } => (Operation::ReadWrite, index_group, index_offset),
            AdsRequest::AddNotification {
                index_group,
                index_offset,
                ..
            } => (Operation::Subscribe, index_group, index_offset),
            _ => return false,
        };
        let entry = self.table.find(operation, *group, *offset);
        entry.is_ok_and(|entry| entry.concurrent)
    }

    /// Calls the handlers for a request, and answers it.
    ///
    /// The only error is a lost connection, which [`serve`](super::serve) notices by itself.
    pub async fn answer(
        &self,
        request: AdsRequest,
        subscriptions: &Subscriptions,
    ) -> crate::Result<()> {
        match request {
            AdsRequest::ReadDeviceInfo(responder) => {
                let request = self.request(Operation::ReadDeviceInfo, Caller::of(&responder));
                match self.call(request).await {
                    Ok(Response::DeviceInfo(version, name)) => responder.ok(version, name),
                    Ok(_) => responder.err(AdsReturnCode::AdsErrDeviceError),
                    Err(code) => responder.err(code),
                }
            }
            AdsRequest::ReadState(responder) => {
                let request = self.request(Operation::ReadState, Caller::of(&responder));
                match self.call(request).await {
                    Ok(Response::State(ads_state, device_state)) => {
                        responder.ok(ads_state, device_state)
                    }
                    Ok(_) => responder.err(AdsReturnCode::AdsErrDeviceError),
                    Err(code) => responder.err(code),
                }
            }
            AdsRequest::WriteControl {
                ads_state,
                device_state,
                data,
                responder,
            } => {
                let request = Request {
                    state: Some((ads_state, device_state)),
                    data,
                    ..self.request(Operation::WriteControl, Caller::of(&responder))
                };
                match self.call(request).await {
                    Ok(_) => responder.ok(),
                    Err(code) => responder.err(code),
                }
            }
            AdsRequest::Read {
                index_group,
                index_offset,
                length,
                responder,
            } => {
                let at = (index_group, index_offset);
                let request = self.read(Caller::of(&responder), at, length);
                match self.data(request).await {
                    Ok(data) => responder.ok(data),
                    Err(code) => responder.err(code),
                }
            }
            AdsRequest::Write {
                index_group,
                index_offset,
                data,
                responder,
            } => {
                let at = (index_group, index_offset);
                let request = self.write(Caller::of(&responder), at, data);
                match self.call(request).await {
                    Ok(_) => responder.ok(),
                    Err(code) => responder.err(code),
                }
            }
            AdsRequest::ReadWrite {
                index_group,
                index_offset,
                read_length,
                data,
                responder,
            } => {
                let at = (index_group, index_offset);
                let request = self.read_write(Caller::of(&responder), at, read_length, data);
                match self.data(request).await {
                    Ok(data) => responder.ok(data),
                    Err(code) => responder.err(code),
                }
            }
            AdsRequest::AddNotification {
                index_group,
                index_offset,
                attributes,
                responder,
            } => {
                let (caller, at) = (Caller::of(&responder), (index_group, index_offset));
                let length = attributes.length();
                match self.subscribe(caller, at, attributes).await {
                    Ok(feed) => subscriptions.start(responder.ok()?, feed, length),
                    Err(code) => responder.err(code)?,
                }
                Ok(())
            }

            // Each part is a request of its own. The client gets one answer, after the last part.
            AdsRequest::SumRead { items, responder } => {
                let caller = Caller::of(&responder);
                let mut results = Vec::with_capacity(items.len());
                for item in &items {
                    let at = (item.index_group(), item.index_offset());
                    let request = Request {
                        is_in_sum_read: true,
                        ..self.read(caller, at, item.length())
                    };
                    results.push(self.data(request).await);
                }
                responder.ok(results)
            }
            AdsRequest::SumWrite { items, responder } => {
                let caller = Caller::of(&responder);
                let mut results = Vec::with_capacity(items.len());
                for item in &items {
                    let at = (item.index_group(), item.index_offset());
                    let request = self.write(caller, at, item.data().to_vec());
                    results.push(self.call(request).await.map(drop));
                }
                responder.ok(results)
            }
            AdsRequest::SumReadWrite { items, responder } => {
                let caller = Caller::of(&responder);
                let mut results = Vec::with_capacity(items.len());
                for item in &items {
                    let at = (item.index_group(), item.index_offset());
                    let (length, data) = (item.read_length(), item.write_data().to_vec());
                    let request = self.read_write(caller, at, length, data);
                    results.push(self.data(request).await);
                }
                responder.ok(results)
            }
            AdsRequest::SumAddNotification { items, responder } => {
                let caller = Caller::of(&responder);
                let (mut results, mut feeds) = (Vec::with_capacity(items.len()), Vec::new());
                for item in &items {
                    let at = (item.index_group(), item.index_offset());
                    let attributes = item.attributes().clone();
                    let length = attributes.length();
                    let feed = self.subscribe(caller, at, attributes).await;
                    results.push(feed.map(|feed| feeds.push((feed, length))));
                }
                // There is a feed for each part that was accepted.
                let notifiers = responder.ok(results)?.into_iter().flatten();
                for (notifier, (feed, length)) in notifiers.zip(feeds) {
                    subscriptions.start(notifier, feed, length);
                }
                Ok(())
            }

            // Dropping the responder refuses the request.
            _ => Ok(()),
        }
    }

    fn read(&self, caller: Caller, at: At, length: u32) -> Request {
        Request {
            address: Some(at),
            length: Some(length),
            ..self.request(Operation::Read, caller)
        }
    }

    fn write(&self, caller: Caller, at: At, data: Vec<u8>) -> Request {
        Request {
            address: Some(at),
            data,
            ..self.request(Operation::Write, caller)
        }
    }

    fn read_write(&self, caller: Caller, at: At, length: u32, data: Vec<u8>) -> Request {
        Request {
            address: Some(at),
            length: Some(length),
            data,
            ..self.request(Operation::ReadWrite, caller)
        }
    }

    async fn subscribe(
        &self,
        caller: Caller,
        at: At,
        attributes: AdsNotificationAttrib,
    ) -> Result<Feed, AdsReturnCode> {
        let request = Request {
            address: Some(at),
            length: Some(attributes.length()),
            attributes: Some(attributes),
            ..self.request(Operation::Subscribe, caller)
        };
        match self.call(request).await? {
            Response::Samples(feed) => Ok(feed),
            _ => Err(AdsReturnCode::AdsErrDeviceError),
        }
    }

    /// Calls the handler for a request that reads, and returns its data.
    async fn data(&self, request: Request) -> Result<Vec<u8>, AdsReturnCode> {
        let length = request.length;
        // A handler checks the length itself, but a layer can answer too.
        match self.call(request).await?.that_fits(length)? {
            Response::Data(data) => Ok(data),
            _ => Err(AdsReturnCode::AdsErrDeviceError),
        }
    }

    /// Passes a request through the layers to its handler. If one of them panics, only this request
    /// fails.
    async fn call(&self, request: Request) -> Answer {
        catch_panic(async move { (self.endpoint)(request).await }).await
    }

    fn request(&self, operation: Operation, caller: Caller) -> Request {
        Request {
            operation,
            client: caller.client,
            server: caller.server,
            address: None,
            length: None,
            state: None,
            attributes: None,
            data: Vec::new(),
            types: self.types.clone(),
            is_in_sum_read: false,
        }
    }
}
