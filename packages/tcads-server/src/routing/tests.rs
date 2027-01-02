use super::*;
use crate::devices::tokio::AdsDevice as Server;
use std::future::pending;
use std::sync::atomic::{AtomicU32, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tcads_client::devices::tokio::AdsDevice;
use tcads_core::protocol::{AdsReadRequest, AdsReadResponse};
use tcads_core::{
    AdsDeviceVersion, AdsReturnCode, AdsState, AdsTypeTarget, AmsAddr, DeviceState, IndexGroup,
    IndexOffset, SumReadRequest, SumReadWriteRequest, SumWriteRequest,
};
use tcads_io::tokio::{AmsReader, AmsWriter};
use tokio::io::{DuplexStream, ReadHalf, WriteHalf, duplex, split};
use tokio::sync::{Notify, Semaphore};
use tokio::task::JoinHandle;
use tokio::time::timeout;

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
