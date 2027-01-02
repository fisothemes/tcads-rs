use super::handler::{Answer, Endpoint, Reply};
use super::table::{Missing, Table};
use super::types::Types;
use super::{Operation, Request};
use crate::tasks::AdsRequest;
use crate::tasks::responder::Responder;
use std::future::poll_fn;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::pin::pin;
use std::sync::Arc;
use std::task::Poll;
use tcads_core::{AdsDeviceVersion, AdsReturnCode, AdsState, AmsAddr, IndexGroup, IndexOffset};

/// A checked router. Turns each request into calls of handlers, and answers it.
pub struct App {
    pub name: String,
    pub version: AdsDeviceVersion,
    pub table: Table,
    pub read_state: Option<Endpoint>,
    pub write_control: Option<Endpoint>,
    pub types: Arc<Types>,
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
            _ => return false,
        };
        let entry = self.table.find(operation, *group, *offset);
        entry.is_ok_and(|entry| entry.concurrent)
    }

    /// Calls the handlers for a request, and answers it.
    ///
    /// The only error is a lost connection, which [`serve`](super::serve) notices by itself.
    pub async fn answer(&self, request: AdsRequest) -> crate::Result<()> {
        match request {
            AdsRequest::ReadDeviceInfo(responder) => responder.ok(self.version, &self.name),
            AdsRequest::ReadState(responder) => {
                let request = self.request(Operation::ReadState, Caller::of(&responder));
                let answer = match &self.read_state {
                    Some(endpoint) => call(endpoint, request).await,
                    None => Ok(Reply::State(AdsState::Run, 0)),
                };
                match answer {
                    Ok(Reply::State(ads_state, device_state)) => {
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
                let answer = match &self.write_control {
                    Some(endpoint) => call(endpoint, request).await,
                    None => Err(AdsReturnCode::AdsErrDeviceSrvNotSupp),
                };
                match answer {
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
                match self.read(Caller::of(&responder), at, length).await {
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
                match self.write(Caller::of(&responder), at, data).await {
                    Ok(()) => responder.ok(),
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
                let (caller, at) = (Caller::of(&responder), (index_group, index_offset));
                match self.read_write(caller, at, read_length, data).await {
                    Ok(data) => responder.ok(data),
                    Err(code) => responder.err(code),
                }
            }

            // Each part is a request of its own. The client gets one answer, after the last part.
            AdsRequest::SumRead { items, responder } => {
                let caller = Caller::of(&responder);
                let mut results = Vec::with_capacity(items.len());
                for item in &items {
                    let at = (item.index_group(), item.index_offset());
                    results.push(match self.table.find(Operation::Read, at.0, at.1) {
                        // A PLC has a different error for this here than in a read.
                        Err(Missing::Group) => Err(AdsReturnCode::AdsErrDeviceInvalidGrp),
                        _ => self.read(caller, at, item.length()).await,
                    });
                }
                responder.ok(results)
            }
            AdsRequest::SumWrite { items, responder } => {
                let caller = Caller::of(&responder);
                let mut results = Vec::with_capacity(items.len());
                for item in &items {
                    let at = (item.index_group(), item.index_offset());
                    results.push(self.write(caller, at, item.data().to_vec()).await);
                }
                responder.ok(results)
            }
            AdsRequest::SumReadWrite { items, responder } => {
                let caller = Caller::of(&responder);
                let mut results = Vec::with_capacity(items.len());
                for item in &items {
                    let at = (item.index_group(), item.index_offset());
                    let (length, data) = (item.read_length(), item.write_data().to_vec());
                    results.push(self.read_write(caller, at, length, data).await);
                }
                responder.ok(results)
            }

            // Dropping the responder refuses the request.
            _ => Ok(()),
        }
    }

    async fn read(&self, caller: Caller, at: At, length: u32) -> Result<Vec<u8>, AdsReturnCode> {
        self.data(
            at,
            Request {
                address: Some(at),
                length: Some(length),
                ..self.request(Operation::Read, caller)
            },
        )
        .await
    }

    async fn write(&self, caller: Caller, at: At, data: Vec<u8>) -> Result<(), AdsReturnCode> {
        self.data(
            at,
            Request {
                address: Some(at),
                data,
                ..self.request(Operation::Write, caller)
            },
        )
        .await
        .map(drop)
    }

    async fn read_write(
        &self,
        caller: Caller,
        at: At,
        length: u32,
        data: Vec<u8>,
    ) -> Result<Vec<u8>, AdsReturnCode> {
        self.data(
            at,
            Request {
                address: Some(at),
                length: Some(length),
                data,
                ..self.request(Operation::ReadWrite, caller)
            },
        )
        .await
    }

    /// Calls the handler for a request with an address. Returns its data, which is empty for a write.
    async fn data(&self, at: At, request: Request) -> Result<Vec<u8>, AdsReturnCode> {
        let entry = self.table.find(request.operation, at.0, at.1);
        let entry = entry.map_err(|missing| match missing {
            Missing::Offset => AdsReturnCode::AdsErrDeviceInvalidOffset,
            Missing::Group | Missing::Operation => AdsReturnCode::AdsErrDeviceSrvNotSupp,
        })?;

        let length = request.length;
        match call(&entry.endpoint, request).await? {
            Reply::Data(data) if length.is_some_and(|length| data.len() > length as usize) => {
                Err(AdsReturnCode::AdsErrDeviceInvalidSize)
            }
            Reply::Data(data) => Ok(data),
            _ => Ok(Vec::new()),
        }
    }

    fn request(&self, operation: Operation, caller: Caller) -> Request {
        Request {
            operation,
            client: caller.client,
            server: caller.server,
            address: None,
            length: None,
            state: None,
            data: Vec::new(),
            types: self.types.clone(),
        }
    }
}

/// Calls a handler. If it panics, only this request fails.
async fn call(endpoint: &Endpoint, request: Request) -> Answer {
    let mut answer = pin!(async move { endpoint(request).await });
    poll_fn(|cx| {
        let poll = catch_unwind(AssertUnwindSafe(|| answer.as_mut().poll(cx)));
        poll.unwrap_or(Poll::Ready(Err(AdsReturnCode::AdsErrDeviceSrvNotSupp)))
    })
    .await
}
