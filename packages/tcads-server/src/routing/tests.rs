use super::*;
use crate::devices::tokio::AdsDevice as Server;
use std::future::{Future, pending};
use std::pin::Pin;
use std::sync::atomic::{AtomicU32, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};
use std::time::Duration;
use tcads_client::devices::tokio::{AdsDevice, NotificationReceiver};
use tcads_core::protocol::{AdsReadRequest, AdsReadResponse};
use tcads_core::{
    AdsDeviceVersion, AdsNotificationAttrib, AdsNotificationHandle, AdsReturnCode, AdsState,
    AdsTransMode, AdsTypeTarget, AmsAddr, DeviceState, IndexGroup, IndexOffset,
    SumAddNotificationRequest, SumReadRequest, SumReadWriteRequest, SumWriteRequest,
};
use tcads_io::tokio::{AmsReader, AmsWriter};
use tokio::io::{DuplexStream, ReadHalf, WriteHalf, duplex, split};
use tokio::sync::{Notify, Semaphore, watch};
use tokio::task::JoinHandle;
use tokio::time::{Instant, timeout};
use tokio_stream::wrappers::WatchStream;
use tokio_stream::{Stream, StreamExt};
use tower::layer::layer_fn;
use tower::limit::ConcurrencyLimitLayer;
use tower::{Layer, Service, ServiceBuilder, service_fn};

const OVEN: u32 = 0x1000;
const SOON: Duration = Duration::from_secs(5);

fn server() -> AmsAddr {
    AmsAddr::new([5, 6, 7, 8, 1, 1], 26777)
}

fn client(port: u16) -> AmsAddr {
    AmsAddr::new([1, 2, 3, 4, 1, 1], port)
}

fn router<S>() -> AdsDeviceRouter<S> {
    AdsDeviceRouter::new().device_info("Oven", AdsDeviceVersion::new(1, 2, 3))
}

type Serving = JoinHandle<crate::Result<()>>;

/// Serves `router` without an AMS router in between.
fn start(router: AdsDeviceRouter) -> (ReadHalf<DuplexStream>, WriteHalf<DuplexStream>, Serving) {
    let (ours, theirs) = duplex(1 << 20);
    let (reader, writer) = split(theirs);
    let device = Server::new(AmsReader::new(reader), AmsWriter::new(writer), server());
    let (reader, writer) = split(ours);
    (reader, writer, tokio::spawn(serve(device, router)))
}

/// Serves `router` to one client.
fn connect(router: AdsDeviceRouter) -> AdsDevice {
    let (reader, writer, _) = start(router);
    let (reader, writer) = (AmsReader::new(reader), AmsWriter::new(writer));
    AdsDevice::new(reader, writer, client(1), SOON)
}

fn at(offset: u32) -> (IndexGroup, IndexOffset) {
    (OVEN.into(), offset.into())
}

/// The error code, if the server sent one.
fn code<T>(result: tcads_client::Result<T>) -> Result<T, AdsReturnCode> {
    result.map_err(|e| match e {
        tcads_client::Error::AdsReturnCode(code) => code,
        e => panic!("{e}"),
    })
}

async fn read_at(
    client: &AdsDevice,
    (group, offset): (IndexGroup, IndexOffset),
    length: u32,
) -> Result<Vec<u8>, AdsReturnCode> {
    code(client.read(server(), group, offset, length).await)
}

async fn write_at(client: &AdsDevice, offset: u32, data: &[u8]) -> Result<(), AdsReturnCode> {
    let (group, offset) = at(offset);
    code(client.write(server(), group, offset, data).await)
}

async fn read_write_at(
    client: &AdsDevice,
    offset: u32,
    data: &[u8],
) -> Result<Vec<u8>, AdsReturnCode> {
    let (group, offset) = at(offset);
    code(client.read_write(server(), group, offset, 32, data).await)
}

async fn one() -> Data<u8> {
    Data(1)
}

async fn two() -> Data<u8> {
    Data(2)
}

async fn three() -> Data<u8> {
    Data(3)
}

#[derive(Clone, Default)]
struct Oven {
    setpoint: Arc<Mutex<f32>>,
}

async fn setpoint(State(oven): State<Oven>) -> Data<f32> {
    Data(*oven.setpoint.lock().unwrap())
}

async fn set_setpoint(State(oven): State<Oven>, Data(new): Data<f32>) -> Result<(), AdsReturnCode> {
    if new > 300.0 {
        return Err(AdsReturnCode::AdsErrDeviceInvalidState);
    }
    *oven.setpoint.lock().unwrap() = new;
    Ok(())
}

async fn double(Data(value): Data<u16>) -> Data<u32> {
    Data(u32::from(value) * 2)
}

fn oven() -> AdsDeviceRouter {
    router()
        .route((OVEN, 4), read(setpoint).write(set_setpoint))
        .route((OVEN, 8), read_write(double))
        .with_state(Oven::default())
}

#[tokio::test]
async fn reads_and_writes_values() {
    let client = connect(oven());
    write_at(&client, 4, &180f32.to_le_bytes()).await.unwrap();
    assert_eq!(
        read_at(&client, at(4), 4).await.unwrap(),
        180f32.to_le_bytes()
    );

    let answer = read_write_at(&client, 8, &21u16.to_le_bytes()).await;
    assert_eq!(answer.unwrap(), 42u32.to_le_bytes());
}

#[tokio::test]
async fn answers_mistakes_with_the_right_error() {
    use AdsReturnCode::{
        AdsErrDeviceInvalidOffset, AdsErrDeviceInvalidSize, AdsErrDeviceInvalidState,
        AdsErrDeviceSrvNotSupp,
    };
    let client = connect(oven().route(
        (OVEN, 20),
        read(async || Data(true)).write(async |_: Data<bool>| ()),
    ));

    let unknown_group = (IndexGroup::new(1), IndexOffset::new(4));
    assert_eq!(
        read_at(&client, unknown_group, 4).await,
        Err(AdsErrDeviceSrvNotSupp)
    );
    assert_eq!(
        read_at(&client, at(5), 4).await,
        Err(AdsErrDeviceInvalidOffset)
    );
    assert_eq!(
        read_at(&client, at(8), 4).await,
        Err(AdsErrDeviceSrvNotSupp)
    );
    assert_eq!(
        read_at(&client, at(4), 2).await,
        Err(AdsErrDeviceInvalidSize)
    );
    assert_eq!(read_at(&client, at(4), 8).await.unwrap().len(), 4);

    assert_eq!(
        write_at(&client, 4, &[0; 2]).await,
        Err(AdsErrDeviceInvalidSize)
    );
    assert_eq!(
        write_at(&client, 4, &[0; 8]).await,
        Err(AdsErrDeviceInvalidSize)
    );
    let too_hot = 900f32.to_le_bytes();
    assert_eq!(
        write_at(&client, 4, &too_hot).await,
        Err(AdsErrDeviceInvalidState)
    );
    assert_eq!(read_at(&client, at(4), 4).await.unwrap(), [0; 4]);
}

#[tokio::test]
async fn bytes_that_are_no_value_are_invalid_data() {
    #[derive(serde::Deserialize, tcads_derive::AdsType)]
    #[repr(i16)]
    enum Mode {
        Off = 0,
        On = 1,
    }
    let set = async |Data(mode): Data<Mode>| assert!(matches!(mode, Mode::Off | Mode::On));
    let client = connect(router().route((OVEN, 0), write(set)));
    assert_eq!(write_at(&client, 0, &1i16.to_le_bytes()).await, Ok(()));
    let invalid = write_at(&client, 0, &7i16.to_le_bytes()).await;
    assert_eq!(invalid, Err(AdsReturnCode::AdsErrDeviceInvalidData));
}

#[tokio::test]
async fn structs_have_the_layout_of_the_target() {
    #[derive(Clone, serde::Serialize, serde::Deserialize, tcads_derive::AdsType)]
    struct Motor {
        running: bool,
        speed: f64,
    }
    let motor = async || {
        Data(Motor {
            running: true,
            speed: 1.5,
        })
    };
    let client = connect(router().route((OVEN, 0), read(motor)));
    let data = read_at(&client, at(0), 64).await.unwrap();
    assert_eq!(
        (data.len(), data[0], &data[8..]),
        (16, 1, &1.5f64.to_le_bytes()[..])
    );

    let client = connect(
        router()
            .route((OVEN, 0), read(motor))
            .target(AdsTypeTarget::X86_4024),
    );
    let data = read_at(&client, at(0), 64).await.unwrap();
    assert_eq!(data.len() as u32, size_of_motor(AdsTypeTarget::X86_4024));

    fn size_of_motor(target: AdsTypeTarget) -> u32 {
        let mut types = tcads_core::AdsTypeSet::new(target);
        types.add::<Motor>().unwrap().size()
    }
}

#[tokio::test]
async fn the_most_exact_route_with_the_operation_wins() {
    let client = connect(
        router()
            .route(OVEN, read(one))
            .route((OVEN, 10..20), read(two))
            .route((OVEN, 15), read(three))
            .route((OVEN, 16), write(async |_: RawData| ())),
    );
    for (offset, value) in [
        (0, 1),
        (9, 1),
        (10, 2),
        (15, 3),
        (16, 2),
        (19, 2),
        (20, 1),
        (u32::MAX, 1),
    ] {
        assert_eq!(
            read_at(&client, at(offset), 1).await,
            Ok(vec![value]),
            "{offset}"
        );
    }
    assert_eq!(write_at(&client, 16, &[1]).await, Ok(()));
    assert_eq!(
        write_at(&client, 15, &[1]).await,
        Err(AdsReturnCode::AdsErrDeviceSrvNotSupp)
    );
}

#[tokio::test]
async fn handlers_see_the_request() {
    let handler = async |group: IndexGroup,
                         offset: IndexOffset,
                         Client(client): Client,
                         RawData(mut data): RawData| {
        data.extend(u32::from(group).to_le_bytes());
        data.extend(u32::from(offset).to_le_bytes());
        data.extend(u16::from(client.port()).to_le_bytes());
        RawData(data)
    };
    let client = connect(router().route((OVEN, 0..100), read_write(handler)));
    let answer = read_write_at(&client, 7, &[9]).await.unwrap();
    assert_eq!(answer, [9, 0, 0x10, 0, 0, 7, 0, 0, 0, 1, 0]);
}

#[tokio::test]
async fn a_user_can_write_extractors() {
    struct OnlyPort(u16);
    impl<S: Sync> FromAdsRequest<S> for OnlyPort {
        async fn from_request(request: &Request, _: &S) -> Result<Self, AdsReturnCode> {
            match request.client().port().into() {
                1 => Ok(Self(1)),
                _ => Err(AdsReturnCode::AdsErrDeviceAccessDenied),
            }
        }
    }
    /// Has a `Data` inside, but does not add its type.
    struct Wrapped(u64);
    impl<S: Sync> FromAdsRequest<S> for Wrapped {
        async fn from_request(request: &Request, state: &S) -> Result<Self, AdsReturnCode> {
            Data::from_request(request, state)
                .await
                .map(|Data(value)| Self(value))
        }
    }
    let handler =
        async |OnlyPort(port): OnlyPort, Wrapped(value): Wrapped| assert_eq!((port, value), (1, 5));
    let client = connect(router().route((OVEN, 0), write(handler)));
    assert_eq!(write_at(&client, 0, &5u64.to_le_bytes()).await, Ok(()));
}

#[tokio::test]
async fn every_device_has_a_name_and_a_state() {
    let client = connect(router());
    let (version, name) = client.read_device_info(server()).await.unwrap();
    assert_eq!(
        (version, name.to_string()),
        (AdsDeviceVersion::new(1, 2, 3), "Oven".into())
    );
    assert_eq!(
        client.read_state(server()).await.unwrap(),
        (AdsState::Run, 0)
    );
    let control = client.write_control(server(), AdsState::Stop, 0, &[]).await;
    assert!(matches!(
        control,
        Err(tcads_client::Error::AdsReturnCode(
            AdsReturnCode::AdsErrDeviceSrvNotSupp
        ))
    ));
}

#[tokio::test]
async fn handlers_can_change_the_state() {
    type Shared = Arc<Mutex<(AdsState, DeviceState)>>;
    let client = connect(
        router()
            .read_state(async |State(state): State<Shared>| *state.lock().unwrap())
            .write_control(
                async |State(state): State<Shared>, new: (AdsState, DeviceState)| {
                    *state.lock().unwrap() = new;
                },
            )
            .with_state(Arc::new(Mutex::new((AdsState::Run, 0)))),
    );
    client
        .write_control(server(), AdsState::Stop, 7, &[])
        .await
        .unwrap();
    assert_eq!(
        client.read_state(server()).await.unwrap(),
        (AdsState::Stop, 7)
    );
}

#[tokio::test]
async fn each_part_of_a_sum_command_has_its_own_result() {
    use AdsReturnCode::{
        AdsErrDeviceInvalidGrp, AdsErrDeviceInvalidOffset, AdsErrDeviceInvalidSize,
        AdsErrDeviceSrvNotSupp,
    };
    let client = connect(oven().route(
        (OVEN, 30),
        read(async || -> Data<u8> { panic!("on purpose") }),
    ));
    let (group, _) = at(0);

    let writes = [
        SumWriteRequest::new(group, 4.into(), &[0, 0, 128, 63]),
        SumWriteRequest::new(group, 4.into(), &[0]),
        SumWriteRequest::new(group, 9.into(), &[0]),
    ];
    let results = client.write_multi(server(), writes).await.unwrap();
    let expected = [
        Ok(()),
        Err(AdsErrDeviceInvalidSize),
        Err(AdsErrDeviceInvalidOffset),
    ];
    assert_eq!(results.iter().collect::<Vec<_>>(), expected);

    let reads = [
        SumReadRequest::new(group, 4.into(), 4),
        SumReadRequest::new(group, 30.into(), 4),
        SumReadRequest::new(1.into(), 0.into(), 4),
        SumReadRequest::new(group, 8.into(), 4),
        SumReadRequest::new(group, 4.into(), 4),
    ];
    let results = client.read_multi(server(), reads).await.unwrap();
    let value = 1f32.to_le_bytes();
    let expected = [
        Ok(&value[..]),
        Err(AdsErrDeviceSrvNotSupp),
        Err(AdsErrDeviceInvalidGrp),
        Err(AdsErrDeviceSrvNotSupp),
        Ok(&value[..]),
    ];
    assert_eq!(results.iter().collect::<Vec<_>>(), expected);

    let both = [
        SumReadWriteRequest::new(group, 8.into(), 4, &[3, 0]),
        SumReadWriteRequest::new(group, 4.into(), 4, &[]),
    ];
    let results = client.read_write_multi(server(), both).await.unwrap();
    let expected = [Ok(&[6, 0, 0, 0][..]), Err(AdsErrDeviceSrvNotSupp)];
    assert_eq!(results.iter().collect::<Vec<_>>(), expected);
}

#[tokio::test]
async fn a_panic_only_fails_its_request() {
    let client = connect(
        router()
            .route(
                (OVEN, 0),
                read(async || -> Data<u8> { panic!("on purpose") }),
            )
            .route((OVEN, 1), read(one)),
    );
    assert_eq!(
        read_at(&client, at(0), 1).await,
        Err(AdsReturnCode::AdsErrDeviceSrvNotSupp)
    );
    assert_eq!(read_at(&client, at(1), 1).await, Ok(vec![1]));
}

#[tokio::test]
async fn requests_of_one_client_wait_for_each_other() {
    // Counts up. The first request takes longest, so without the order it would be the last one.
    let calls = Arc::new(Mutex::new(Vec::new()));
    let log = calls.clone();
    let slow = async move |offset: IndexOffset| {
        let offset = u32::from(offset);
        tokio::time::sleep(Duration::from_millis(30 / (offset + 1) as u64)).await;
        log.lock().unwrap().push(offset);
        Data(0u8)
    };
    let client = connect(router().route(OVEN, read(slow)));
    let read = |offset| read_at(&client, at(offset), 1);
    let results = tokio::join!(read(0), read(1), read(2), read(3));
    assert_eq!(
        results,
        (Ok(vec![0]), Ok(vec![0]), Ok(vec![0]), Ok(vec![0]))
    );
    assert_eq!(*calls.lock().unwrap(), [0, 1, 2, 3]);
}

#[tokio::test]
async fn a_concurrent_route_does_not_wait() {
    let gate = Arc::new(Notify::new());
    let app = router()
        .route(
            (OVEN, 0),
            read(async |State(gate): State<Arc<Notify>>| {
                gate.notified().await;
                Data(0u8)
            }),
        )
        .route(
            (OVEN, 1),
            read(async |State(gate): State<Arc<Notify>>| {
                gate.notify_one();
                Data(1u8)
            })
            .concurrent(),
        )
        .with_state(gate);
    let client = connect(app);
    // The first one only ends because the second one runs at the same time.
    let both = async { tokio::join!(read_at(&client, at(0), 1), read_at(&client, at(1), 1)) };
    assert_eq!(
        timeout(SOON, both).await.unwrap(),
        (Ok(vec![0]), Ok(vec![1]))
    );
}

#[tokio::test]
async fn clients_do_not_wait_for_each_other() {
    let app = router()
        .route((OVEN, 0), read(pending::<Data<u8>>))
        .route((OVEN, 1), read(one));
    let (reader, writer, _serving) = start(app);
    let (mut reader, mut writer) = (AmsReader::new(reader), AmsWriter::new(writer));
    for (port, offset) in [(1, 0), (2, 1)] {
        let (group, offset) = at(offset);
        let request = AdsReadRequest::new(server(), client(port), 9, group, offset, 1);
        writer.write_frame(&request.into_frame()).await.unwrap();
    }
    let frame = timeout(SOON, reader.read_frame()).await.unwrap().unwrap();
    let answer = AdsReadResponse::try_from(&frame).unwrap();
    assert_eq!(
        (*answer.header().target(), answer.data()),
        (client(2), &[1][..])
    );
}

#[tokio::test]
async fn waiting_requests_are_dropped_with_the_connection() {
    let (started, finish, calls) = (
        Arc::new(Notify::new()),
        Arc::new(Semaphore::new(0)),
        Arc::new(AtomicU32::new(0)),
    );
    let (on_start, on_finish, count) = (started.clone(), finish.clone(), calls.clone());
    let slow = async move |_: RawData| {
        on_start.notify_one();
        let _ = on_finish.acquire().await;
        count.fetch_add(1, SeqCst);
    };
    let (reader, writer, serving) = start(router().route((OVEN, 0), write(slow)));
    let device = AdsDevice::new(
        AmsReader::new(reader),
        AmsWriter::new(writer),
        client(1),
        SOON,
    );
    let writes = async { tokio::join!(write_at(&device, 0, &[1]), write_at(&device, 0, &[2])) };
    tokio::select! {
        _ = writes => panic!("nothing was answered yet"),
        _ = started.notified() => {}
    }
    serving.abort();
    let _ = serving.await;

    // The one that was running ends, the one behind it never starts.
    finish.add_permits(10);
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(calls.load(SeqCst), 1);
}

#[tokio::test]
async fn serve_ends_with_the_connection() {
    let (reader, writer, serving) = start(router());
    drop((reader, writer));
    timeout(SOON, serving).await.unwrap().unwrap().unwrap();
}

#[tokio::test]
async fn mistakes_are_found_before_serving() {
    async fn mistake(router: AdsDeviceRouter) -> SetupError {
        let (_reader, _writer, serving) = start(router);
        match timeout(SOON, serving).await.unwrap().unwrap() {
            Err(crate::Error::Setup(error)) => error,
            other => panic!("{other:?}"),
        }
    }
    let error = mistake(AdsDeviceRouter::new()).await;
    assert_eq!(error, SetupError::MissingDeviceInfo);

    let long = AdsDeviceRouter::new()
        .device_info("A name that is too long", AdsDeviceVersion::new(1, 0, 0));
    assert!(matches!(
        mistake(long).await,
        SetupError::InvalidDeviceName { .. }
    ));

    let error = mistake(router().route((OVEN, 5..5), read(one))).await;
    assert!(matches!(error, SetupError::EmptyRange(_)));

    let twice = [
        router()
            .route((OVEN, 0), read(one))
            .route((OVEN, 0), read(two)),
        router().route((OVEN, 0), read(one).read(two)),
        router()
            .route((OVEN, 0..10), read(one))
            .route((OVEN, 9..=12), read(two)),
        router()
            .route(OVEN, read(one))
            .route(IndexGroup::new(OVEN), read(two)),
    ];
    for router in twice {
        assert!(matches!(
            mistake(router).await,
            SetupError::OverlappingRoutes { .. }
        ));
    }
    let error = mistake(
        router()
            .route((OVEN, 0..10), read(one))
            .route((OVEN, 9..=12), read(two)),
    )
    .await;
    assert_eq!(
        error.to_string(),
        "two handlers for Read overlap: index group 0x1000, index offsets 0x0..0xa and index group 0x1000, index offsets 0x9..0xd"
    );
}

#[test]
fn routes_next_to_each_other_do_not_overlap() {
    let app = router()
        .route((OVEN, 0..10), read(one))
        .route((OVEN, 10..=u32::MAX), read(two))
        .route((OVEN, 10), read(three))
        .route((OVEN, 0..10), write(async |_: RawData| ()));
    assert!(app.finish().is_ok());
}

// Subscriptions

const CYCLIC: AdsTransMode = AdsTransMode::ServerCycle;
const ON_CHANGE: AdsTransMode = AdsTransMode::ServerOnChange;

fn attributes(length: u32, mode: AdsTransMode, cycle: u64) -> AdsNotificationAttrib {
    AdsNotificationAttrib::new(length, mode, Duration::ZERO, Duration::from_millis(cycle))
}

struct Subscriber(NotificationReceiver, AdsNotificationHandle);

impl Subscriber {
    async fn open(
        client: &AdsDevice,
        offset: u32,
        attributes: AdsNotificationAttrib,
    ) -> Result<Self, AdsReturnCode> {
        let (group, offset) = at(offset);
        let opened = client.add_notification(server(), group, offset, attributes);
        code(opened.await).map(|(samples, handle)| Self(samples, handle))
    }

    /// The next sample. Empty if the server ended the subscription.
    async fn next(&mut self) -> Vec<u8> {
        let sample = timeout(SOON, self.0.recv()).await.unwrap().unwrap();
        sample.value().to_vec()
    }

    async fn nothing(&mut self) {
        let sample = timeout(Duration::from_millis(60), self.0.recv()).await;
        assert!(sample.is_err(), "{sample:?}");
    }
}

/// A value that a test changes, and how often the handler was called.
#[derive(Clone)]
struct Value {
    value: watch::Receiver<u8>,
    calls: Arc<AtomicU32>,
}

fn value() -> (watch::Sender<u8>, Value) {
    let (sender, value) = watch::channel(1);
    (
        sender,
        Value {
            value,
            calls: Arc::default(),
        },
    )
}

async fn current(State(state): State<Value>) -> Result<Data<u8>, AdsReturnCode> {
    state.calls.fetch_add(1, SeqCst);
    match *state.value.borrow() {
        0 => Err(AdsReturnCode::AdsErrDeviceNotReady),
        255 => panic!("on purpose"),
        value => Ok(Data(value)),
    }
}

async fn watched(State(state): State<Value>) -> Samples<impl Stream<Item = Data<u8>>> {
    Samples::new(WatchStream::new(state.value).map(Data))
}

#[tokio::test]
async fn poll_sends_the_first_value_and_then_changes() {
    let (sender, state) = value();
    let client = connect(
        router()
            .route((OVEN, 0), subscribe(poll(current)))
            .with_state(state.clone()),
    );
    let mut samples = Subscriber::open(&client, 0, attributes(1, ON_CHANGE, 5))
        .await
        .unwrap();
    assert_eq!(samples.next().await, [1]);
    samples.nothing().await;
    assert!(state.calls.load(SeqCst) > 1);
    sender.send(2).unwrap();
    assert_eq!(samples.next().await, [2]);
    samples.nothing().await;
}

#[tokio::test]
async fn poll_skips_errors_and_panics() {
    let (sender, state) = value();
    let client = connect(
        router()
            .route((OVEN, 0), subscribe(poll(current)))
            .with_state(state),
    );
    let mut samples = Subscriber::open(&client, 0, attributes(1, CYCLIC, 1))
        .await
        .unwrap();
    for wrong in [0, 255] {
        sender.send(wrong).unwrap();
        // Samples from before the change can still arrive.
        while timeout(Duration::from_millis(60), samples.0.recv())
            .await
            .is_ok()
        {}
        sender.send(3).unwrap();
        assert_eq!(samples.next().await, [3]);
    }
}

#[tokio::test]
async fn both_sources_send_each_cycle_in_cyclic_mode() {
    let (_sender, state) = value();
    let app = router()
        .route((OVEN, 0), subscribe(poll(current)))
        .route((OVEN, 1), subscribe(watched))
        .with_state(state);
    let client = connect(app);
    for offset in [0, 1] {
        let mut samples = Subscriber::open(&client, offset, attributes(1, CYCLIC, 20))
            .await
            .unwrap();
        let start = Instant::now();
        for _ in 0..5 {
            assert_eq!(samples.next().await, [1]);
        }
        assert!(
            start.elapsed() >= Duration::from_millis(60),
            "{:?}",
            start.elapsed()
        );
    }
}

#[tokio::test]
async fn samples_have_the_newest_value_of_each_cycle() {
    let (sender, state) = value();
    let client = connect(
        router()
            .route((OVEN, 0), subscribe(watched))
            .with_state(state),
    );
    let mut samples = Subscriber::open(&client, 0, attributes(1, ON_CHANGE, 100))
        .await
        .unwrap();
    assert_eq!(samples.next().await, [1]);
    for value in 2..=9 {
        sender.send(value).unwrap();
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
    assert_eq!(samples.next().await, [9]);

    // Back to the old value within a cycle: the client does not see it.
    sender.send(10).unwrap();
    tokio::time::sleep(Duration::from_millis(1)).await;
    sender.send(9).unwrap();
    assert!(
        timeout(Duration::from_millis(250), samples.0.recv())
            .await
            .is_err()
    );
}

#[tokio::test]
async fn every_sends_each_item_and_the_end() {
    let three = async || Samples::every(tokio_stream::iter([1u8, 1, 2]).map(Data));
    let client = connect(router().route((OVEN, 0), subscribe(three)));
    let mut samples = Subscriber::open(&client, 0, attributes(1, ON_CHANGE, 10_000))
        .await
        .unwrap();
    for expected in [&[1u8][..], &[1], &[2], &[]] {
        assert_eq!(samples.next().await, expected);
    }
}

#[tokio::test]
async fn the_last_value_is_sent_before_the_end() {
    let three = async || Samples::new(tokio_stream::iter([1u8, 2, 3]).map(Data));
    let client = connect(router().route((OVEN, 0), subscribe(three)));
    for mode in [CYCLIC, ON_CHANGE] {
        let mut samples = Subscriber::open(&client, 0, attributes(1, mode, 10_000))
            .await
            .unwrap();
        assert_eq!(samples.next().await, [3]);
        assert!(samples.next().await.is_empty());
    }
}

#[tokio::test]
async fn a_stream_without_end_does_not_block_others() {
    let endless = || tokio_stream::iter(std::iter::repeat(Data(7u8)));
    let app = router()
        .route((OVEN, 0), read(one))
        .route((OVEN, 1), subscribe(async move || Samples::new(endless())))
        .route(
            (OVEN, 2),
            subscribe(async move || Samples::every(endless())),
        );
    let client = connect(app);
    for offset in [1, 2] {
        let mut samples = Subscriber::open(&client, offset, attributes(1, ON_CHANGE, 1))
            .await
            .unwrap();
        assert_eq!(samples.next().await, [7]);
        assert_eq!(
            timeout(SOON, read_at(&client, at(0), 1)).await.unwrap(),
            Ok(vec![1])
        );
        client
            .delete_notification(server(), samples.1)
            .await
            .unwrap();
    }
}

#[tokio::test]
async fn subscriptions_are_refused_with_the_right_error() {
    use AdsReturnCode::{
        AdsErrDeviceInvalidOffset, AdsErrDeviceInvalidParm, AdsErrDeviceInvalidSize,
        AdsErrDeviceNotReady, AdsErrDeviceSrvNotSupp,
    };
    let (sender, state) = value();
    let refused = async || Err::<Samples<tokio_stream::Empty<Data<u8>>>, _>(AdsErrDeviceNotReady);
    let app = router()
        .route((OVEN, 0), subscribe(poll(current)))
        .route((OVEN, 1), subscribe(watched))
        .route((OVEN, 2), read(one))
        .route((OVEN, 3), subscribe(refused))
        .with_state(state);
    let client = connect(app);
    let open = async |offset, length, mode| {
        let opened = Subscriber::open(&client, offset, attributes(length, mode, 10)).await;
        opened.map(drop)
    };
    for offset in [0, 1] {
        assert_eq!(
            open(offset, 0, ON_CHANGE).await,
            Err(AdsErrDeviceInvalidSize)
        );
        for mode in [0, 1, 2, 5, 6, 99] {
            let opened = open(offset, 1, mode.into()).await;
            assert_eq!(opened, Err(AdsErrDeviceInvalidParm), "{mode}");
        }
        assert_eq!(open(offset, 8, CYCLIC).await, Ok(()));
    }
    assert_eq!(open(2, 1, CYCLIC).await, Err(AdsErrDeviceSrvNotSupp));
    assert_eq!(open(3, 1, CYCLIC).await, Err(AdsErrDeviceNotReady));
    assert_eq!(open(4, 1, CYCLIC).await, Err(AdsErrDeviceInvalidOffset));
    sender.send(0).unwrap();
    assert_eq!(open(0, 1, CYCLIC).await, Err(AdsErrDeviceNotReady));
}

/// Says when it is dropped.
struct Dropped(Arc<Notify>);

impl Drop for Dropped {
    fn drop(&mut self) {
        self.0.notify_one();
    }
}

/// A subscription without values, whose stream says when it is dropped.
fn silent(dropped: Arc<Notify>) -> AdsDeviceRouter {
    let silent = async |State(dropped): State<Arc<Notify>>| {
        let guard = Dropped(dropped);
        Samples::new(tokio_stream::pending::<Data<u8>>().map(move |item| {
            let _ = &guard;
            item
        }))
    };
    router()
        .route((OVEN, 0), subscribe(silent))
        .with_state(dropped)
}

#[tokio::test]
async fn the_stream_is_dropped_when_the_client_unsubscribes() {
    let dropped = Arc::new(Notify::new());
    let client = connect(silent(dropped.clone()));
    // The second round would fail if the first one left something behind.
    for _ in 0..2 {
        let samples = Subscriber::open(&client, 0, attributes(1, ON_CHANGE, 1))
            .await
            .unwrap();
        client
            .delete_notification(server(), samples.1)
            .await
            .unwrap();
        timeout(SOON, dropped.notified()).await.unwrap();
    }
}

#[tokio::test]
async fn the_stream_is_dropped_when_serve_ends() {
    for abort in [true, false] {
        let dropped = Arc::new(Notify::new());
        let (reader, writer, serving) = start(silent(dropped.clone()));
        let client = AdsDevice::new(
            AmsReader::new(reader),
            AmsWriter::new(writer),
            client(1),
            SOON,
        );
        let _samples = Subscriber::open(&client, 0, attributes(1, ON_CHANGE, 1))
            .await
            .unwrap();
        if abort {
            serving.abort();
        } else {
            drop(client);
            drop(_samples);
        }
        timeout(SOON, dropped.notified()).await.unwrap();
    }
}

#[tokio::test]
async fn a_sum_command_opens_many_subscriptions() {
    let (_sender, state) = value();
    let app = router()
        .route((OVEN, 0), subscribe(poll(current)))
        .route((OVEN, 1), read(one))
        .route(
            (OVEN, 2),
            subscribe(async || Samples::every(tokio_stream::iter([Data(5u8)]))),
        )
        .with_state(state);
    let client = connect(app);
    let (group, _) = at(0);
    let parts = [0, 1, 2]
        .map(|o| SumAddNotificationRequest::new(group, o.into(), attributes(1, ON_CHANGE, 10)));
    let opened = client
        .add_multi_notification(server(), parts)
        .await
        .unwrap();
    let mut values = Vec::new();
    for result in opened {
        values.push(match result {
            Ok((handle, samples)) => Ok(Subscriber(samples, handle).next().await),
            Err(code) => Err(code),
        });
    }
    assert_eq!(
        values,
        [
            Ok(vec![1]),
            Err(AdsReturnCode::AdsErrDeviceSrvNotSupp),
            Ok(vec![5])
        ]
    );
}

#[tokio::test]
async fn handlers_see_the_attributes_of_a_subscription() {
    let cycle =
        async |attributes: AdsNotificationAttrib| Data(attributes.cycle_time().as_millis() as u8);
    let maybe = async |attributes: Option<AdsNotificationAttrib>| Data(attributes.is_some());
    let app = router()
        .route((OVEN, 0), read(cycle).subscribe(poll(cycle)))
        .route((OVEN, 1), read(maybe).subscribe(poll(maybe)));
    let client = connect(app);
    for (offset, in_read, in_sample) in [
        (0, Err(AdsReturnCode::AdsErrDeviceError), 33),
        (1, Ok(vec![0]), 1),
    ] {
        assert_eq!(read_at(&client, at(offset), 1).await, in_read);
        let mut samples = Subscriber::open(&client, offset, attributes(1, ON_CHANGE, 33))
            .await
            .unwrap();
        assert_eq!(samples.next().await, [in_sample]);
    }
}

// Variables

#[tokio::test]
async fn clients_read_write_and_watch_a_variable() {
    let setpoint = Variable::new(180u16);
    let client = connect(router().route((OVEN, 0), setpoint.clone()));
    assert_eq!(
        read_at(&client, at(0), 2).await.unwrap(),
        180u16.to_le_bytes()
    );

    let mut samples = Subscriber::open(&client, 0, attributes(2, ON_CHANGE, 5))
        .await
        .unwrap();
    assert_eq!(samples.next().await, 180u16.to_le_bytes());
    write_at(&client, 0, &200u16.to_le_bytes()).await.unwrap();
    assert_eq!(setpoint.get(), 200);
    assert_eq!(samples.next().await, 200u16.to_le_bytes());
    setpoint.update(|value| *value += 5);
    assert_eq!(samples.next().await, 205u16.to_le_bytes());
    setpoint.update(|_| ());
    samples.nothing().await;

    let size = Err(AdsReturnCode::AdsErrDeviceInvalidSize);
    assert_eq!(write_at(&client, 0, &[1]).await, size);
    assert_eq!(setpoint.get(), 205);
    let short = Subscriber::open(&client, 0, attributes(1, ON_CHANGE, 5)).await;
    assert_eq!(short.map(drop), size);
}

#[tokio::test]
async fn a_program_sees_what_clients_write() {
    let setpoint = Variable::new(1u8);
    let client = connect(router().route((OVEN, 0), setpoint.clone()));
    let mut changes = setpoint.changes();
    let early = timeout(Duration::from_millis(20), changes.next()).await;
    assert!(early.is_err(), "the value did not change yet");
    write_at(&client, 0, &[2]).await.unwrap();
    assert_eq!(timeout(SOON, changes.next()).await.unwrap(), Some(2));
    // Only the newest, also as a stream.
    for value in [3, 4] {
        write_at(&client, 0, &[value]).await.unwrap();
    }
    assert_eq!(
        timeout(SOON, StreamExt::next(&mut changes)).await.unwrap(),
        Some(4)
    );
}

#[tokio::test]
async fn changes_end_with_the_variable() {
    let variable = Variable::new(1);
    let mut changes = variable.changes();
    let clone = variable.clone();
    drop(variable);
    clone.update(|value| *value = 2);
    drop(clone);
    assert_eq!(changes.next().await, Some(2));
    assert_eq!(changes.next().await, None);
    assert_eq!(changes.next().await, None);
}

#[test]
fn no_update_is_lost() {
    let count = Variable::new(0);
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| (0..1000).for_each(|_| count.update(|n| *n += 1)));
        }
    });
    assert_eq!(count.get(), 4000);
}

#[tokio::test]
async fn a_variable_works_with_and_without_a_state() {
    let shared = Variable::new(7u8);
    let get = async |State(variable): State<Variable<u8>>| Data(variable.get());
    let app = router()
        .route((OVEN, 0), read(get))
        .route((OVEN, 1), shared.clone())
        .with_state(shared.clone())
        .route((OVEN, 2), shared);
    let client = connect(app);
    write_at(&client, 2, &[8]).await.unwrap();
    for offset in 0..3 {
        assert_eq!(read_at(&client, at(offset), 1).await, Ok(vec![8]));
    }
    let only_read = Err(AdsReturnCode::AdsErrDeviceSrvNotSupp);
    assert_eq!(write_at(&client, 0, &[9]).await, only_read);
}

// Layers and groups

type Log = Arc<Mutex<Vec<String>>>;

/// Writes its name, the operation, and how it ended.
#[derive(Clone)]
struct LogLayer(&'static str, Log);

#[derive(Clone)]
struct LogService<S>(LogLayer, S);

fn log(name: &'static str, log: &Log) -> LogLayer {
    LogLayer(name, log.clone())
}

impl<S> Layer<S> for LogLayer {
    type Service = LogService<S>;

    fn layer(&self, inner: S) -> LogService<S> {
        LogService(self.clone(), inner)
    }
}

impl<S> Service<Request> for LogService<S>
where
    S: Service<Request, Response = Response, Future: Send + 'static>,
{
    type Response = Response;
    type Error = S::Error;
    type Future = Pin<Box<dyn Future<Output = Result<Response, S::Error>> + Send>>;

    fn poll_ready(&mut self, cx: &mut Context<'_>) -> Poll<Result<(), S::Error>> {
        self.1.poll_ready(cx)
    }

    fn call(&mut self, request: Request) -> Self::Future {
        let (LogLayer(name, log), operation) = (self.0.clone(), request.operation());
        let answer = self.1.call(request);
        Box::pin(async move {
            let answer = answer.await;
            let ended = if answer.is_ok() { "ok" } else { "error" };
            log.lock()
                .unwrap()
                .push(format!("{name} {operation:?} {ended}"));
            answer
        })
    }
}

/// What was logged since the last call. The innermost layer comes first.
fn taken(log: &Log) -> Vec<String> {
    std::mem::take(&mut log.lock().unwrap())
}

fn refuse() -> impl AdsLayer + Clone + Sync {
    layer_fn(|_: Next| {
        service_fn(async |_: Request| Err::<Response, _>(AdsReturnCode::AdsErrDeviceAccessDenied))
    })
}

const DENIED: AdsReturnCode = AdsReturnCode::AdsErrDeviceAccessDenied;

async fn ignore(_: RawData) {}

#[tokio::test]
async fn layers_run_at_four_levels_from_the_outside_in() {
    let all = Log::default();
    let group = router_without_info()
        .layer(log("group 1", &all))
        .route(
            (OVEN, 0),
            read(
                one.layer(log("handler 1", &all))
                    .layer(log("handler 2", &all)),
            )
            .layer(log("route 1", &all))
            .write(ignore)
            .layer(log("route 2", &all)),
        )
        .layer(log("group 2", &all));
    let app = router()
        .layer(log("router 1", &all))
        .merge(group)
        .route((OVEN, 1), read(one))
        .layer(log("router 2", &all));
    let client = connect(app);

    read_at(&client, at(0), 1).await.unwrap();
    let names = [
        "handler 1",
        "handler 2",
        "route 1",
        "route 2",
        "group 1",
        "group 2",
        "router 1",
        "router 2",
    ];
    assert_eq!(taken(&all), names.map(|name| format!("{name} Read ok")));

    write_at(&client, 0, &[1]).await.unwrap();
    assert_eq!(
        taken(&all),
        names[2..]
            .iter()
            .map(|name| format!("{name} Write ok"))
            .collect::<Vec<_>>()
    );

    // Outside of the group, and where there is no route.
    read_at(&client, at(1), 1).await.unwrap();
    assert_eq!(taken(&all), ["router 1 Read ok", "router 2 Read ok"]);
    read_at(&client, at(2), 1).await.unwrap_err();
    assert_eq!(taken(&all), ["router 1 Read error", "router 2 Read error"]);
    client.read_device_info(server()).await.unwrap();
    client.read_state(server()).await.unwrap();
    client
        .write_control(server(), AdsState::Stop, 0, &[])
        .await
        .unwrap_err();
    assert_eq!(
        taken(&all),
        [
            "router 1 ReadDeviceInfo ok",
            "router 2 ReadDeviceInfo ok",
            "router 1 ReadState ok",
            "router 2 ReadState ok",
            "router 1 WriteControl error",
            "router 2 WriteControl error",
        ]
    );
}

fn router_without_info<S>() -> AdsDeviceRouter<S> {
    AdsDeviceRouter::new()
}

#[tokio::test]
async fn a_group_can_restrict_one_operation_of_an_address() {
    let operators = router_without_info()
        .route((OVEN, 0), write(ignore))
        .route((OVEN, 0..10), read(two))
        .layer(refuse());
    let app = router()
        .route((OVEN, 0), read(one))
        .merge(operators)
        .route((OVEN, 5), write(ignore.layer(refuse())).read(three));
    let client = connect(app);
    assert_eq!(read_at(&client, at(0), 1).await, Ok(vec![1]));
    assert_eq!(write_at(&client, 0, &[1]).await, Err(DENIED));
    assert_eq!(read_at(&client, at(1), 1).await, Err(DENIED));
    assert_eq!(read_at(&client, at(5), 1).await, Ok(vec![3]));
    assert_eq!(write_at(&client, 5, &[1]).await, Err(DENIED));
}

#[tokio::test]
async fn groups_in_groups_can_have_their_own_state() {
    let all = Log::default();
    let get = async |State(value): State<u8>| Data(value);
    let inner = router_without_info()
        .route((OVEN, 1), read(get))
        .layer(log("inner", &all))
        .with_state(1);
    let outer = router_without_info()
        .route((OVEN, 2), read(get))
        .layer(log("outer", &all))
        .with_state(2)
        .merge(inner);
    let client = connect(
        router()
            .route((OVEN, 3), read(get))
            .merge(outer)
            .with_state(3),
    );
    for (value, logged) in [
        (1, &["inner Read ok", "outer Read ok"][..]),
        (2, &["outer Read ok"]),
        (3, &[]),
    ] {
        assert_eq!(read_at(&client, at(value.into()), 1).await, Ok(vec![value]));
        assert_eq!(taken(&all), logged);
    }
}

#[tokio::test]
async fn each_part_of_a_sum_command_passes_the_layers() {
    let all = Log::default();
    let secret = router_without_info()
        .route((OVEN, 1), read(two))
        .layer(refuse());
    let client = connect(
        router()
            .route((OVEN, 0), read(one))
            .merge(secret)
            .layer(log("all", &all)),
    );
    let parts = [at(0), at(1), (1.into(), 0.into())]
        .map(|(group, offset)| SumReadRequest::new(group, offset, 1));
    let results = client.read_multi(server(), parts).await.unwrap();
    let expected = [
        Ok(&[1][..]),
        Err(DENIED),
        Err(AdsReturnCode::AdsErrDeviceInvalidGrp),
    ];
    assert_eq!(results.iter().collect::<Vec<_>>(), expected);
    assert_eq!(
        taken(&all),
        ["all Read ok", "all Read error", "all Read error"]
    );
}

#[tokio::test]
async fn a_layer_runs_once_for_a_subscription() {
    let all = Log::default();
    let app = router()
        .route((OVEN, 0), subscribe(poll(one.layer(log("poll", &all)))))
        .route(
            (OVEN, 1),
            subscribe(
                (async || Samples::every(tokio_stream::iter([Data(1u8), Data(2)])))
                    .layer(log("stream", &all)),
            ),
        )
        .route((OVEN, 2), subscribe(poll(one)).layer(refuse()));
    let client = connect(app);
    for (offset, name) in [(0, "poll"), (1, "stream")] {
        let mut samples = Subscriber::open(&client, offset, attributes(1, CYCLIC, 1))
            .await
            .unwrap();
        samples.next().await;
        samples.next().await;
        assert_eq!(taken(&all), [format!("{name} Subscribe ok")]);
    }
    let refused = Subscriber::open(&client, 2, attributes(1, CYCLIC, 1)).await;
    assert_eq!(refused.map(drop), Err(DENIED));
}

#[tokio::test]
async fn slow_handlers_get_a_timeout() {
    let timeout = TimeoutLayer::new(Duration::from_millis(20));
    let app = router()
        .route((OVEN, 0), read(pending::<Data<u8>>))
        .route((OVEN, 1), read(one).subscribe(poll(one)))
        .layer(timeout);
    let client = connect(app);
    assert_eq!(
        read_at(&client, at(0), 1).await,
        Err(AdsReturnCode::AdsErrDeviceTimeout)
    );
    assert_eq!(read_at(&client, at(1), 1).await, Ok(vec![1]));
    // The subscription lasts longer than the timeout.
    let mut samples = Subscriber::open(&client, 1, attributes(1, CYCLIC, 30))
        .await
        .unwrap();
    for _ in 0..3 {
        assert_eq!(samples.next().await, [1]);
    }
}

#[tokio::test]
async fn layers_of_tower_work() {
    let all = Log::default();
    // The first one is the outermost.
    let stack = ServiceBuilder::new()
        .layer(tower::timeout::TimeoutLayer::new(Duration::from_millis(20)))
        .layer(log("top", &all))
        .layer(log("bottom", &all));
    let app = router()
        .route((OVEN, 0), read(one))
        .route((OVEN, 1), read(pending::<Data<u8>>))
        .layer(stack);
    let client = connect(app);
    assert_eq!(read_at(&client, at(0), 1).await, Ok(vec![1]));
    assert_eq!(taken(&all), ["bottom Read ok", "top Read ok"]);
    // An error that the router does not know.
    assert_eq!(
        read_at(&client, at(1), 1).await,
        Err(AdsReturnCode::AdsErrDeviceError)
    );
}

#[tokio::test]
async fn a_limit_counts_for_the_whole_group() {
    let running = Arc::new((AtomicU32::new(0), AtomicU32::new(0)));
    let slow = async |State(running): State<Arc<(AtomicU32, AtomicU32)>>| {
        let now = running.0.fetch_add(1, SeqCst) + 1;
        running.1.fetch_max(now, SeqCst);
        tokio::time::sleep(Duration::from_millis(10)).await;
        running.0.fetch_sub(1, SeqCst);
        Data(1u8)
    };
    for (limit, most) in [(1, 1), (10, 3)] {
        let group = router_without_info()
            .route((OVEN, 0), read(slow).concurrent())
            .route((OVEN, 1), read(slow).concurrent())
            .route((OVEN, 2), read(slow).concurrent())
            .layer(ConcurrencyLimitLayer::new(limit));
        running.1.store(0, SeqCst);
        let client = connect(router().merge(group).with_state(running.clone()));
        let read = |offset| read_at(&client, at(offset), 1);
        let results = tokio::join!(read(0), read(1), read(2));
        assert_eq!(results, (Ok(vec![1]), Ok(vec![1]), Ok(vec![1])));
        assert_eq!(running.1.load(SeqCst), most);
    }
}

#[tokio::test]
async fn layers_see_errors_and_panics_and_can_answer() {
    let all = Log::default();
    let answer = layer_fn(|_: Next| {
        service_fn(async |_: Request| Ok::<_, AdsReturnCode>(Response::Data(vec![1, 2])))
    });
    let broken = layer_fn(|_: Next| {
        service_fn(async |_: Request| -> Result<Response, AdsReturnCode> { panic!("on purpose") })
    });
    let app = router()
        .route(
            (OVEN, 0),
            read(async || -> Data<u8> { panic!("on purpose") }),
        )
        .route((OVEN, 1), read(async || Data(0u32)))
        .route((OVEN, 2), read(one).layer(answer))
        .route((OVEN, 3), read(one).layer(broken))
        .layer(log("all", &all));
    let client = connect(app);
    assert_eq!(
        read_at(&client, at(0), 1).await,
        Err(AdsReturnCode::AdsErrDeviceSrvNotSupp)
    );
    assert_eq!(
        read_at(&client, at(1), 1).await,
        Err(AdsReturnCode::AdsErrDeviceInvalidSize)
    );
    assert_eq!(taken(&all), ["all Read error", "all Read error"]);
    assert_eq!(read_at(&client, at(2), 2).await, Ok(vec![1, 2]));
    assert_eq!(
        read_at(&client, at(2), 1).await,
        Err(AdsReturnCode::AdsErrDeviceInvalidSize)
    );
    assert_eq!(
        read_at(&client, at(3), 1).await,
        Err(AdsReturnCode::AdsErrDeviceSrvNotSupp)
    );
}

#[test]
fn mistakes_in_groups_are_found() {
    let version = AdsDeviceVersion::new(1, 0, 0);
    let groups = [
        (
            "device_info",
            router_without_info().device_info("Group", version),
        ),
        (
            "read_state",
            router_without_info().read_state(async || AdsState::Run),
        ),
        (
            "write_control",
            router_without_info().write_control(async || ()),
        ),
        (
            "target",
            router_without_info().target(AdsTypeTarget::X64_4026),
        ),
    ];
    for (setting, group) in groups {
        let error = router().merge(group).finish().err();
        assert_eq!(error, Some(SetupError::SettingInGroup(setting)));
    }
    let group = || router_without_info().route((OVEN, 0), read(one));
    for app in [
        router().merge(group()).merge(group().layer(refuse())),
        router().route((OVEN, 0), read(two)).merge(group()),
        router().route((OVEN, 0), read(one).read(two).layer(refuse())),
    ] {
        assert!(matches!(
            app.finish(),
            Err(SetupError::OverlappingRoutes { .. })
        ));
    }
}
