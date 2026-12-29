use super::error::AdsEventError;
use super::filetime::WindowsFileTime;
use super::string::c_string;
use super::symbol::Guid;

/// A message or alarm of the TwinCAT 3 event logger.
///
/// Beckhoff does not document this format. It was worked out from the traffic of its own client, so
/// fields can be missing here.
///
/// # Wire Format
///
/// All positions count from the start of the event. Fields that do not apply to an event, such as
/// the alarm fields of a message, can hold left-over memory.
///
/// | Offset | Size | Field                                                           |
/// |--------|------|-----------------------------------------------------------------|
/// | 0      | 16   | `class`                                                         |
/// | 16     | 4    | `id`                                                            |
/// | 20     | 4    | `alarm_id`                                                      |
/// | 24     | 2    | `severity`, see [`AdsEventSeverity`]                            |
/// | 26     | 2    | Not used                                                        |
/// | 28     | 4    | Number of entries in the source table                           |
/// | 32     | 4    | Position of the source table, `120`                             |
/// | 36     | 4    | Length of the source table with its data                        |
/// | 40     | 1    | `is_raised`, for an alarm                                       |
/// | 41     | 1    | Unknown                                                         |
/// | 42     | 2    | `1` for an alarm and `0` for a message, in lists of events      |
/// | 44     | 4    | `unique_id`                                                     |
/// | 48     | 8    | `time_raised`                                                   |
/// | 56     | 8    | `time_cleared`, for an alarm                                    |
/// | 64     | 8    | Unknown                                                         |
/// | 72     | 2    | `confirmation`, for an alarm, see [`AdsEventConfirmation`]      |
/// | 74     | 6    | Not used                                                        |
/// | 80     | 8    | `time_confirmed`, for an alarm                                  |
/// | 88     | 8    | Position and length of `json_attribute`                         |
/// | 96     | 4    | Number of `arguments`                                           |
/// | 100    | 8    | Position and length of the argument types, `u16` each           |
/// | 108    | 8    | Position and length of the argument data                        |
/// | 116    | 4    | Not used                                                        |
/// | 120    | dyn  | Source table: type, position and length of each entry (`u32`)   |
///
/// The type of a source entry is `1` for `source_id`, `2` for `source_guid` and `4` for
/// `source_name`.
#[derive(serde::Serialize, serde::Deserialize, Debug, Clone, PartialEq)]
pub struct AdsEvent {
    event_type: AdsEventType,
    class: Guid,
    id: u32,
    alarm_id: u32,
    severity: AdsEventSeverity,
    unique_id: u32,
    is_raised: bool,
    time_raised: Option<WindowsFileTime>,
    time_cleared: Option<WindowsFileTime>,
    confirmation: AdsEventConfirmation,
    time_confirmed: Option<WindowsFileTime>,
    source_id: Option<u32>,
    source_guid: Option<Guid>,
    source_name: Option<String>,
    json_attribute: String,
    arguments: Vec<AdsEventArgument>,
}

impl AdsEvent {
    /// Length of the part before the source table in bytes.
    pub const MIN_LENGTH: usize = 120;

    const SOURCE_ENTRY_LENGTH: usize = 12;
    const SOURCE_ID: u32 = 1;
    const SOURCE_GUID: u32 = 2;
    const SOURCE_NAME: u32 = 4;

    /// Creates a message to send. The event logger sets the time.
    ///
    /// `class` is the ID of the event class in the order Windows stores it in. Convert one that was
    /// parsed from text with [`Guid::swap_fields`].
    pub fn new_message(class: Guid, id: u32, severity: AdsEventSeverity) -> Self {
        Self {
            event_type: AdsEventType::Message,
            class,
            id,
            alarm_id: 0,
            severity,
            unique_id: 0,
            is_raised: false,
            time_raised: None,
            time_cleared: None,
            confirmation: AdsEventConfirmation::NotSupported,
            time_confirmed: None,
            source_id: None,
            source_guid: None,
            source_name: None,
            json_attribute: String::new(),
            arguments: Vec::new(),
        }
    }

    /// Sets the name of the source.
    pub fn with_source_name(mut self, name: impl Into<String>) -> Self {
        self.source_name = Some(name.into());
        self
    }

    /// Sets the ID of the source.
    pub fn with_source_id(mut self, id: u32) -> Self {
        self.source_id = Some(id);
        self
    }

    /// Sets the GUID of the source.
    pub fn with_source_guid(mut self, guid: Guid) -> Self {
        self.source_guid = Some(guid);
        self
    }

    /// Sets the JSON attribute, additional data in a format of your choice.
    pub fn with_json_attribute(mut self, json: impl Into<String>) -> Self {
        self.json_attribute = json.into();
        self
    }

    /// Sets the arguments that are filled into the text of the event.
    pub fn with_arguments(mut self, arguments: impl Into<Vec<AdsEventArgument>>) -> Self {
        self.arguments = arguments.into();
        self
    }

    /// Returns whether this is a message or an alarm.
    pub fn event_type(&self) -> AdsEventType {
        self.event_type
    }

    /// Returns the ID of the event class, in the order Windows stores it in.
    ///
    /// Use [`Guid::swap_fields`] to get it the way TwinCAT XAE shows it.
    pub fn class(&self) -> &Guid {
        &self.class
    }

    /// Returns the ID of the event within its class.
    pub fn id(&self) -> u32 {
        self.id
    }

    /// Returns the number that identifies an alarm while TwinCAT runs.
    ///
    /// The messages of a PLC program have one as well. It is `0` for messages sent over ADS.
    pub fn alarm_id(&self) -> u32 {
        self.alarm_id
    }

    /// Returns the severity.
    pub fn severity(&self) -> AdsEventSeverity {
        self.severity
    }

    /// Returns the number the event logger gave this occurrence. It stays the same when an alarm is
    /// confirmed or cleared.
    pub fn unique_id(&self) -> u32 {
        self.unique_id
    }

    /// Returns `true` if this is an alarm that is raised and not cleared yet.
    pub fn is_raised(&self) -> bool {
        self.is_raised
    }

    /// Returns when the message was sent or the alarm was raised.
    pub fn time_raised(&self) -> Option<WindowsFileTime> {
        self.time_raised
    }

    /// Returns when the alarm was cleared.
    pub fn time_cleared(&self) -> Option<WindowsFileTime> {
        self.time_cleared
    }

    /// Returns whether the alarm needs a confirmation and got it.
    pub fn confirmation(&self) -> AdsEventConfirmation {
        self.confirmation
    }

    /// Returns when the alarm was confirmed.
    pub fn time_confirmed(&self) -> Option<WindowsFileTime> {
        self.time_confirmed
    }

    /// Returns the ID of the source, e.g. the object ID of a TcCOM module.
    pub fn source_id(&self) -> Option<u32> {
        self.source_id
    }

    /// Returns the GUID of the source.
    pub fn source_guid(&self) -> Option<&Guid> {
        self.source_guid.as_ref()
    }

    /// Returns the name of the source.
    pub fn source_name(&self) -> Option<&str> {
        self.source_name.as_deref()
    }

    /// Returns the JSON attribute, empty if there is none.
    pub fn json_attribute(&self) -> &str {
        &self.json_attribute
    }

    /// Returns the arguments that are filled into the text of the event.
    pub fn arguments(&self) -> &[AdsEventArgument] {
        &self.arguments
    }

    /// Encodes the event the way the event logger expects a message to send.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut sources: Vec<(u32, Vec<u8>)> = Vec::new();
        if let Some(id) = self.source_id {
            sources.push((Self::SOURCE_ID, id.to_le_bytes().to_vec()));
        }
        if let Some(guid) = &self.source_guid {
            sources.push((Self::SOURCE_GUID, guid.as_bytes().to_vec()));
        }
        if let Some(name) = &self.source_name {
            sources.push((Self::SOURCE_NAME, null_terminated(name)));
        }

        let mut source_table = Vec::new();
        let mut position = Self::MIN_LENGTH + sources.len() * Self::SOURCE_ENTRY_LENGTH;
        for (source_type, data) in &sources {
            for value in [*source_type, position as u32, data.len() as u32] {
                source_table.extend_from_slice(&value.to_le_bytes());
            }
            position += data.len();
        }
        for (_, data) in &sources {
            source_table.extend_from_slice(data);
        }

        let json = match self.json_attribute.as_str() {
            "" => Vec::new(),
            json => null_terminated(json),
        };
        let (types, data) = AdsEventArgument::encode_all(&self.arguments);

        let time = |time: Option<WindowsFileTime>| time.map_or(0, u64::from).to_le_bytes();
        let json_position = Self::MIN_LENGTH + source_table.len();
        let types_position = json_position + json.len();
        let data_position = types_position + types.len();

        let mut bytes = Vec::with_capacity(data_position + data.len());
        bytes.extend_from_slice(self.class.as_bytes());
        for value in [
            self.id,
            self.alarm_id,
            u16::from(self.severity).into(),
            sources.len() as u32,
            Self::MIN_LENGTH as u32,
            source_table.len() as u32,
        ] {
            bytes.extend_from_slice(&value.to_le_bytes());
        }
        bytes.extend_from_slice(&[self.is_raised.into(), 0]);
        bytes.extend_from_slice(&u16::from(self.event_type).to_le_bytes());
        bytes.extend_from_slice(&self.unique_id.to_le_bytes());
        bytes.extend_from_slice(&time(self.time_raised));
        bytes.extend_from_slice(&time(self.time_cleared));
        bytes.extend_from_slice(&[0; 8]);
        bytes.extend_from_slice(&u16::from(self.confirmation).to_le_bytes());
        bytes.extend_from_slice(&[0; 6]);
        bytes.extend_from_slice(&time(self.time_confirmed));
        for value in [
            json_position,
            json.len(),
            self.arguments.len(),
            types_position,
            types.len(),
            data_position,
            data.len(),
            0,
        ] {
            bytes.extend_from_slice(&(value as u32).to_le_bytes());
        }
        bytes.extend_from_slice(&source_table);
        bytes.extend_from_slice(&json);
        bytes.extend_from_slice(&types);
        bytes.extend_from_slice(&data);
        bytes
    }

    /// Tries to parse an event of a known type from the start of `data`.
    ///
    /// Notifications do not store the type of the event reliably, so it has to come from the
    /// [kind](AdsEventChangeKind) of the notification.
    pub fn try_from_slice(data: &[u8], event_type: AdsEventType) -> Result<Self, AdsEventError> {
        Ok(Self::parse(data, Some(event_type))?.0)
    }

    /// Tries to parse the events of a list, which follow each other without a gap.
    pub fn try_list_from_slice(mut data: &[u8]) -> Result<Vec<Self>, AdsEventError> {
        let mut events = Vec::new();
        while !data.is_empty() {
            let (event, length) = Self::parse(data, None)?;
            events.push(event);
            data = &data[length..];
        }
        Ok(events)
    }

    /// Returns the event and its length.
    fn parse(
        data: &[u8],
        event_type: Option<AdsEventType>,
    ) -> Result<(Self, usize), AdsEventError> {
        if data.len() < Self::MIN_LENGTH {
            return Err(AdsEventError::TooShort {
                expected: Self::MIN_LENGTH,
                got: data.len(),
            });
        }

        let u16_at = |i: usize| u16::from_le_bytes([data[i], data[i + 1]]);
        let u32_at =
            |i: usize| u32::from_le_bytes([data[i], data[i + 1], data[i + 2], data[i + 3]]);
        let guid_at = |i: usize| Guid::try_from_slice(&data[i..i + Guid::LENGTH]);
        let time_at = |i: usize| {
            let time = u64::from(u32_at(i)) | u64::from(u32_at(i + 4)) << 32;
            (time != 0).then(|| WindowsFileTime::from(time))
        };

        let event_type = event_type.unwrap_or_else(|| u16_at(42).into());
        let is_alarm = event_type == AdsEventType::Alarm;

        // The table is followed by its data.
        let sources = slice(data, u32_at(32), u32_at(36))?;
        let mut length = end(u32_at(32), u32_at(36));

        let (mut source_id, mut source_guid, mut source_name) = (None, None, None);
        for entry in 0..u32_at(28) as usize {
            let entry = sources
                .as_chunks::<{ Self::SOURCE_ENTRY_LENGTH }>()
                .0
                .get(entry)
                .ok_or(AdsEventError::InvalidSource)?;
            let field =
                |i: usize| u32::from_le_bytes([entry[i], entry[i + 1], entry[i + 2], entry[i + 3]]);
            let value = slice(data, field(4), field(8))?;
            let invalid = |_| AdsEventError::InvalidSource;

            match field(0) {
                Self::SOURCE_ID => {
                    let id = value.try_into().map_err(|_| AdsEventError::InvalidSource)?;
                    source_id = Some(u32::from_le_bytes(id));
                }
                Self::SOURCE_GUID => {
                    source_guid = Some(Guid::try_from_slice(value).map_err(invalid)?);
                }
                Self::SOURCE_NAME => source_name = Some(c_string(value)),
                _ => {}
            }
        }

        let json = slice(data, u32_at(88), u32_at(92))?;
        let types = slice(data, u32_at(100), u32_at(104))?;
        let values = slice(data, u32_at(108), u32_at(112))?;
        for position in [88, 100, 108] {
            length = length.max(end(u32_at(position), u32_at(position + 4)));
        }

        let event = Self {
            event_type,
            class: guid_at(0).map_err(|_| AdsEventError::InvalidSource)?,
            id: u32_at(16),
            alarm_id: u32_at(20),
            severity: u16_at(24).into(),
            unique_id: u32_at(44),
            is_raised: is_alarm && data[40] != 0,
            time_raised: time_at(48),
            time_cleared: time_at(56).filter(|_| is_alarm),
            confirmation: if is_alarm {
                u16_at(72).into()
            } else {
                AdsEventConfirmation::NotSupported
            },
            time_confirmed: time_at(80).filter(|_| is_alarm),
            source_id,
            source_guid,
            source_name,
            json_attribute: c_string(json),
            arguments: AdsEventArgument::decode_all(types, values)?,
        };

        Ok((event, length.max(Self::MIN_LENGTH)))
    }
}

/// Returns where a field ends. An empty field can have any position, so it ends nowhere.
fn end(position: u32, length: u32) -> usize {
    match length {
        0 => 0,
        _ => (position as usize).saturating_add(length as usize),
    }
}

fn slice(data: &[u8], position: u32, length: u32) -> Result<&[u8], AdsEventError> {
    if length == 0 {
        return Ok(&[]);
    }

    let end = end(position, length);
    data.get(position as usize..end)
        .ok_or(AdsEventError::TooShort {
            expected: end,
            got: data.len(),
        })
}

fn null_terminated(text: &str) -> Vec<u8> {
    let mut bytes = text.as_bytes().to_vec();
    bytes.push(0);
    bytes
}

/// Whether an [`AdsEvent`] is a message or an alarm.
#[derive(serde::Serialize, serde::Deserialize, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AdsEventType {
    /// Something that happened once.
    Message,
    /// A state that lasts until it is cleared.
    Alarm,
    /// A type not defined in the library.
    Unknown(u16),
}

impl From<u16> for AdsEventType {
    fn from(value: u16) -> Self {
        match value {
            0 => Self::Message,
            1 => Self::Alarm,
            value => Self::Unknown(value),
        }
    }
}

impl From<AdsEventType> for u16 {
    fn from(value: AdsEventType) -> Self {
        match value {
            AdsEventType::Message => 0,
            AdsEventType::Alarm => 1,
            AdsEventType::Unknown(value) => value,
        }
    }
}

/// How serious an [`AdsEvent`] is.
#[derive(serde::Serialize, serde::Deserialize, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AdsEventSeverity {
    Verbose,
    Info,
    Warning,
    Error,
    Critical,
    /// A severity not defined in the library.
    Unknown(u16),
}

impl From<u16> for AdsEventSeverity {
    fn from(value: u16) -> Self {
        match value {
            0 => Self::Verbose,
            1 => Self::Info,
            2 => Self::Warning,
            3 => Self::Error,
            4 => Self::Critical,
            value => Self::Unknown(value),
        }
    }
}

impl From<AdsEventSeverity> for u16 {
    fn from(value: AdsEventSeverity) -> Self {
        match value {
            AdsEventSeverity::Verbose => 0,
            AdsEventSeverity::Info => 1,
            AdsEventSeverity::Warning => 2,
            AdsEventSeverity::Error => 3,
            AdsEventSeverity::Critical => 4,
            AdsEventSeverity::Unknown(value) => value,
        }
    }
}

/// Whether an alarm needs a confirmation and got it.
#[derive(serde::Serialize, serde::Deserialize, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AdsEventConfirmation {
    /// The event cannot be confirmed.
    NotSupported,
    /// The alarm can be confirmed, but does not need it now.
    NotRequired,
    /// The alarm waits for its confirmation.
    WaitForConfirmation,
    /// The alarm was confirmed.
    Confirmed,
    /// The confirmation was reset.
    Reset,
    /// A state not defined in the library.
    Unknown(u16),
}

impl From<u16> for AdsEventConfirmation {
    fn from(value: u16) -> Self {
        match value {
            0 => Self::NotSupported,
            1 => Self::NotRequired,
            2 => Self::WaitForConfirmation,
            3 => Self::Confirmed,
            4 => Self::Reset,
            value => Self::Unknown(value),
        }
    }
}

impl From<AdsEventConfirmation> for u16 {
    fn from(value: AdsEventConfirmation) -> Self {
        match value {
            AdsEventConfirmation::NotSupported => 0,
            AdsEventConfirmation::NotRequired => 1,
            AdsEventConfirmation::WaitForConfirmation => 2,
            AdsEventConfirmation::Confirmed => 3,
            AdsEventConfirmation::Reset => 4,
            AdsEventConfirmation::Unknown(value) => value,
        }
    }
}

/// A value that is filled into the text of an [`AdsEvent`].
///
/// # Wire Format
///
/// The types (`u16`) and the values of all arguments are stored in separate lists. The values follow
/// each other without a gap. Text has a null terminator. It is UTF-8 if it was sent over ADS, and a
/// `STRING` or `WSTRING` if it comes from a PLC program. All of them are decoded to
/// [`String`](Self::String), which is encoded as UTF-8.
#[derive(serde::Serialize, serde::Deserialize, Debug, Clone, PartialEq)]
pub enum AdsEventArgument {
    Bool(bool),
    I8(i8),
    I16(i16),
    I32(i32),
    I64(i64),
    U8(u8),
    U16(u16),
    U32(u32),
    U64(u64),
    F32(f32),
    F64(f64),
    String(String),
    /// Arguments from the first one that the library cannot decode. Without its length, the values
    /// after it cannot be found either.
    Unknown {
        /// The types of this argument and all after it.
        types: Vec<u16>,
        /// The values of this argument and all after it.
        data: Vec<u8>,
    },
}

impl AdsEventArgument {
    /// Encodes the types and the values of `arguments`.
    pub fn encode_all(arguments: &[Self]) -> (Vec<u8>, Vec<u8>) {
        let (mut types, mut data) = (Vec::new(), Vec::new());

        for argument in arguments {
            let mut add = |argument_type: u16, value: &[u8]| {
                types.extend_from_slice(&argument_type.to_le_bytes());
                data.extend_from_slice(value);
            };

            match argument {
                Self::Bool(value) => add(1, &[u8::from(*value)]),
                Self::I8(value) => add(2, &value.to_le_bytes()),
                Self::I16(value) => add(3, &value.to_le_bytes()),
                Self::I32(value) => add(4, &value.to_le_bytes()),
                Self::I64(value) => add(5, &value.to_le_bytes()),
                Self::U8(value) => add(6, &value.to_le_bytes()),
                Self::U16(value) => add(7, &value.to_le_bytes()),
                Self::U32(value) => add(8, &value.to_le_bytes()),
                Self::U64(value) => add(9, &value.to_le_bytes()),
                Self::F32(value) => add(10, &value.to_le_bytes()),
                Self::F64(value) => add(11, &value.to_le_bytes()),
                Self::String(value) => add(21, &null_terminated(value)),
                Self::Unknown {
                    types: more_types,
                    data: more_data,
                } => {
                    types.extend(more_types.iter().flat_map(|t| t.to_le_bytes()));
                    data.extend_from_slice(more_data);
                }
            }
        }

        (types, data)
    }

    /// Decodes arguments from the lists of their types and values.
    pub fn decode_all(types: &[u8], mut data: &[u8]) -> Result<Vec<Self>, AdsEventError> {
        fn take<const N: usize>(data: &mut &[u8]) -> Result<[u8; N], AdsEventError> {
            let (value, rest) = data.split_first_chunk().ok_or(AdsEventError::TooShort {
                expected: N,
                got: data.len(),
            })?;
            *data = rest;
            Ok(*value)
        }

        let types: Vec<u16> = types
            .as_chunks::<2>()
            .0
            .iter()
            .map(|t| u16::from_le_bytes(*t))
            .collect();
        let mut arguments = Vec::with_capacity(types.len());

        for (i, argument_type) in types.iter().enumerate() {
            arguments.push(match argument_type {
                1 => Self::Bool(take::<1>(&mut data)?[0] != 0),
                2 => Self::I8(i8::from_le_bytes(take(&mut data)?)),
                3 => Self::I16(i16::from_le_bytes(take(&mut data)?)),
                4 => Self::I32(i32::from_le_bytes(take(&mut data)?)),
                5 => Self::I64(i64::from_le_bytes(take(&mut data)?)),
                6 => Self::U8(u8::from_le_bytes(take(&mut data)?)),
                7 => Self::U16(u16::from_le_bytes(take(&mut data)?)),
                8 => Self::U32(u32::from_le_bytes(take(&mut data)?)),
                9 => Self::U64(u64::from_le_bytes(take(&mut data)?)),
                10 => Self::F32(f32::from_le_bytes(take(&mut data)?)),
                11 => Self::F64(f64::from_le_bytes(take(&mut data)?)),
                // A `STRING` of a PLC program, or UTF-8.
                14 | 21 => {
                    let length = data
                        .iter()
                        .position(|&b| b == 0)
                        .map_or(data.len(), |null| null + 1);
                    let (text, rest) = data.split_at(length);
                    data = rest;
                    Self::String(c_string(text))
                }
                // A `WSTRING` of a PLC program.
                15 => {
                    let (units, _) = data.as_chunks::<2>();
                    let length = units.iter().position(|unit| *unit == [0, 0]);
                    let text: Vec<u16> = units[..length.unwrap_or(units.len())]
                        .iter()
                        .map(|unit| u16::from_le_bytes(*unit))
                        .collect();
                    data = &data[length.map_or(data.len(), |length| (length + 1) * 2)..];
                    Self::String(String::from_utf16_lossy(&text))
                }
                _ => {
                    arguments.push(Self::Unknown {
                        types: types[i..].to_vec(),
                        data: data.to_vec(),
                    });
                    break;
                }
            });
        }

        Ok(arguments)
    }
}

/// A change the event logger reports to its subscribers.
///
/// # Wire Format
///
/// | Offset | Size | Field                                                  |
/// |--------|------|--------------------------------------------------------|
/// | 0      | 4    | Version, `1`                                           |
/// | 4      | 2    | `kind`, see [`AdsEventChangeKind`]                     |
/// | 6      | 2    | Not used                                               |
/// | 8      | 4    | Length of `event`                                      |
/// | 12     | dyn  | `event`, see [`AdsEvent`]                              |
#[derive(serde::Serialize, serde::Deserialize, Debug, Clone, PartialEq)]
pub struct AdsEventChange {
    kind: AdsEventChangeKind,
    event: AdsEvent,
}

impl AdsEventChange {
    /// Length of the part before the event in bytes.
    pub const HEADER_LENGTH: usize = 12;

    /// Returns what happened.
    pub fn kind(&self) -> AdsEventChangeKind {
        self.kind
    }

    /// Returns the event as it is after the change.
    pub fn event(&self) -> &AdsEvent {
        &self.event
    }

    /// Takes the event out.
    pub fn into_event(self) -> AdsEvent {
        self.event
    }

    /// Tries to parse a notification of the event logger.
    ///
    /// Returns `None` for the heartbeat it sends every 500 ms, and for kinds of notifications that are
    /// not defined in the library.
    pub fn try_from_slice(data: &[u8]) -> Result<Option<Self>, AdsEventError> {
        let Some((header, rest)) = data.split_first_chunk::<{ Self::HEADER_LENGTH }>() else {
            return Err(AdsEventError::TooShort {
                expected: Self::HEADER_LENGTH,
                got: data.len(),
            });
        };

        let kind = match u16::from_le_bytes([header[4], header[5]]) {
            0 => AdsEventChangeKind::MessageSent,
            1 => AdsEventChangeKind::AlarmRaised,
            2 => AdsEventChangeKind::AlarmCleared,
            6 => AdsEventChangeKind::AlarmConfirmed,
            _ => return Ok(None),
        };
        let event_type = match kind {
            AdsEventChangeKind::MessageSent => AdsEventType::Message,
            _ => AdsEventType::Alarm,
        };

        let length = u32::from_le_bytes([header[8], header[9], header[10], header[11]]);
        let event = AdsEvent::try_from_slice(slice(rest, 0, length)?, event_type)?;

        Ok(Some(Self { kind, event }))
    }
}

/// What happened to the event of an [`AdsEventChange`].
#[derive(serde::Serialize, serde::Deserialize, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AdsEventChangeKind {
    /// A message was sent.
    MessageSent,
    /// An alarm was raised.
    AlarmRaised,
    /// An alarm was cleared.
    AlarmCleared,
    /// An alarm was confirmed.
    AlarmConfirmed,
}

#[cfg(test)]
mod tests {
    use super::*;

    const CLASS: [u8; 16] = [
        0x1e, 0xb5, 0xa0, 0x7c, 0, 0, 0, 0x40, 0x80, 0, 1, 0x23, 0x45, 0x67, 0x89, 0xab,
    ];

    fn hex(text: &str) -> Vec<u8> {
        text.split_whitespace()
            .map(|byte| u8::from_str_radix(byte, 16).unwrap())
            .collect()
    }

    /// Captured from TwinCAT 3.1.4026. An alarm that waits for its confirmation was confirmed.
    fn confirmed_alarm() -> Vec<u8> {
        hex("01 00 00 00 06 00 00 00 93 00 00 00 \
             1e b5 a0 7c 00 00 00 40 80 00 01 23 45 67 89 ab 0b 00 00 00 fe ff ff ff 04 00 a8 00 \
             01 00 00 00 78 00 00 00 1b 00 00 00 01 02 01 00 03 00 00 00 a0 0f 9c bc b2 97 dd 01 \
             00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 03 00 41 00 1a 04 01 0c \
             60 a4 c5 c5 b2 97 dd 01 93 00 00 00 00 00 00 00 00 00 00 00 93 00 00 00 00 00 00 00 \
             93 00 00 00 00 00 00 00 17 05 81 01 04 00 00 00 84 00 00 00 0f 00 00 00 \
             74 63 61 64 73 2d 6c 61 62 20 74 65 73 74 00 65 74 49 64")
    }

    /// Captured from TwinCAT 3.1.4026. The alarm fields hold left-over memory.
    fn message() -> Vec<u8> {
        hex("01 00 00 00 00 00 00 00 df 00 00 00 \
             1e b5 a0 7c 00 00 00 40 80 00 01 23 45 67 89 ab 03 00 00 00 00 00 00 00 02 00 00 00 \
             03 00 00 00 78 00 00 00 47 00 00 00 1a 00 00 00 05 00 00 00 80 0f d0 c6 b2 97 dd 01 \
             10 00 00 00 38 45 23 7c 6e 02 00 00 00 00 00 00 1d 00 00 00 01 00 00 00 \
             02 00 00 00 00 00 00 00 bf 00 00 00 00 00 00 00 06 00 00 00 bf 00 00 00 0c 00 00 00 \
             cb 00 00 00 14 00 00 00 01 00 00 00 01 00 00 00 9c 00 00 00 04 00 00 00 \
             02 00 00 00 a0 00 00 00 10 00 00 00 04 00 00 00 b0 00 00 00 0f 00 00 00 \
             44 33 22 11 04 03 02 01 06 05 08 07 09 0a 0b 0c 0d 0e 0f 10 \
             74 63 61 64 73 2d 6c 61 62 20 74 65 73 74 00 \
             01 00 06 00 03 00 08 00 05 00 0a 00 \
             01 07 fe ff 09 00 00 00 fb ff ff ff ff ff ff ff 00 00 80 3e")
    }

    #[test]
    fn decodes_confirmed_alarm() {
        let change = AdsEventChange::try_from_slice(&confirmed_alarm())
            .unwrap()
            .unwrap();
        let event = change.event();

        assert_eq!(change.kind(), AdsEventChangeKind::AlarmConfirmed);
        assert_eq!(event.event_type(), AdsEventType::Alarm);
        assert_eq!(event.class(), &Guid::new(CLASS));
        assert_eq!((event.id(), event.alarm_id()), (11, 0xFFFF_FFFE));
        assert_eq!(event.severity(), AdsEventSeverity::Critical);
        assert_eq!(event.unique_id(), 3);
        assert!(event.is_raised());
        assert_eq!(event.confirmation(), AdsEventConfirmation::Confirmed);
        assert_eq!(event.time_raised().map(u64::from), Some(134430357815300000));
        assert_eq!(event.time_cleared(), None);
        assert_eq!(
            event.time_confirmed().map(u64::from),
            Some(134430357969020000)
        );
        assert_eq!(event.source_name(), Some("tcads-lab test"));
        assert_eq!((event.source_id(), event.source_guid()), (None, None));
        assert_eq!(event.json_attribute(), "");
        assert!(event.arguments().is_empty());
    }

    #[test]
    fn decodes_message_and_ignores_left_over_memory() {
        let change = AdsEventChange::try_from_slice(&message()).unwrap().unwrap();
        let event = change.into_event();

        assert_eq!(event.event_type(), AdsEventType::Message);
        assert_eq!(event.severity(), AdsEventSeverity::Warning);
        assert!(!event.is_raised());
        assert_eq!(event.confirmation(), AdsEventConfirmation::NotSupported);
        assert_eq!((event.time_cleared(), event.time_confirmed()), (None, None));
        assert_eq!(event.source_id(), Some(0x1122_3344));
        assert_eq!(event.source_guid().unwrap().as_bytes()[..4], [4, 3, 2, 1]);
        assert_eq!(event.source_name(), Some("tcads-lab test"));
        assert_eq!(
            event.arguments(),
            [
                AdsEventArgument::Bool(true),
                AdsEventArgument::U8(7),
                AdsEventArgument::I16(-2),
                AdsEventArgument::U32(9),
                AdsEventArgument::I64(-5),
                AdsEventArgument::F32(0.25),
            ]
        );
    }

    fn sample_message() -> AdsEvent {
        AdsEvent::new_message(Guid::new(CLASS), 2, AdsEventSeverity::Info)
            .with_source_id(0x1122_3344)
            .with_source_name("tcads-lab test")
            .with_json_attribute("{\"lab\":1}")
            .with_arguments([
                AdsEventArgument::I32(42),
                AdsEventArgument::String("hello".into()),
                AdsEventArgument::F64(1.5),
            ])
    }

    #[test]
    fn encodes_message_like_the_beckhoff_client() {
        let bytes = sample_message().to_bytes();

        // What the client sent, except for fields it leaves uninitialized.
        let captured = hex(
            "a3 00 00 00 0a 00 00 00 03 00 00 00 ad 00 00 00 06 00 00 00 b3 00 00 00 12 00 00 00",
        );
        let tables = hex(
            "01 00 00 00 90 00 00 00 04 00 00 00 04 00 00 00 94 00 00 00 0f 00 00 00 44 33 22 11 \
             74 63 61 64 73 2d 6c 61 62 20 74 65 73 74 00 7b 22 6c 61 62 22 3a 31 7d 00 \
             04 00 15 00 0b 00 2a 00 00 00 68 65 6c 6c 6f 00 00 00 00 00 00 00 f8 3f",
        );

        assert_eq!(bytes.len(), 0xc5);
        assert_eq!(bytes[..16], CLASS);
        assert_eq!(
            bytes[16..40],
            hex("02 00 00 00 00 00 00 00 01 00 00 00 02 00 00 00 78 00 00 00 2b 00 00 00")
        );
        assert_eq!(bytes[88..116], captured);
        assert_eq!(bytes[120..], tables);
    }

    #[test]
    fn list_round_trip() {
        let mut alarm = AdsEvent::new_message(Guid::new(CLASS), 5, AdsEventSeverity::Error);
        alarm.event_type = AdsEventType::Alarm;
        alarm.is_raised = true;
        alarm.confirmation = AdsEventConfirmation::WaitForConfirmation;
        alarm.time_raised = Some(WindowsFileTime::from(1_000));
        let events = [sample_message(), alarm, sample_message()];

        let data: Vec<u8> = events.iter().flat_map(AdsEvent::to_bytes).collect();

        assert_eq!(AdsEvent::try_list_from_slice(&data).unwrap(), events);
        assert!(AdsEvent::try_list_from_slice(&[]).unwrap().is_empty());
        assert!(AdsEvent::try_list_from_slice(&data[..data.len() - 1]).is_err());
    }

    /// The first two are what a PLC program sent for `AddString('P-101')` and `AddDInt(-7)`.
    #[test]
    fn decodes_text_of_a_plc_program() {
        let types = [14u16, 4, 14, 15, 6].map(u16::to_le_bytes).concat();
        let mut data = b"P-101\0\xF9\xFF\xFF\xFFgr\xFCn\0".to_vec();
        data.extend("gr\u{fc}n\0".encode_utf16().flat_map(u16::to_le_bytes));
        data.push(9);

        let expected = [
            AdsEventArgument::String("P-101".into()),
            AdsEventArgument::I32(-7),
            AdsEventArgument::String("gr\u{fc}n".into()),
            AdsEventArgument::String("gr\u{fc}n".into()),
            AdsEventArgument::U8(9),
        ];

        assert_eq!(
            AdsEventArgument::decode_all(&types, &data).unwrap(),
            expected
        );
        // Without its terminator, the text takes everything that is left.
        for length in 0..data.len() {
            let _ = AdsEventArgument::decode_all(&types, &data[..length]);
        }
    }

    #[test]
    fn keeps_arguments_it_cannot_decode() {
        let types = [4u16, 18, 1].map(u16::to_le_bytes).concat();
        let data = [&7i32.to_le_bytes()[..], &[1, 2, 3, 4, 5, 6, 7, 8, 1]].concat();

        let arguments = AdsEventArgument::decode_all(&types, &data).unwrap();

        assert_eq!(
            arguments,
            [
                AdsEventArgument::I32(7),
                AdsEventArgument::Unknown {
                    types: vec![18, 1],
                    data: vec![1, 2, 3, 4, 5, 6, 7, 8, 1]
                }
            ]
        );
        assert_eq!(AdsEventArgument::encode_all(&arguments), (types, data));
    }

    #[test]
    fn skips_heartbeats_and_unknown_kinds() {
        for kind in [10, 77] {
            let mut data = vec![1, 0, 0, 0, kind, 0];
            data.resize(16, 0xAA);
            assert_eq!(AdsEventChange::try_from_slice(&data), Ok(None));
        }
    }

    #[test]
    fn never_panics_on_damaged_data() {
        for data in [message(), confirmed_alarm()] {
            for length in 0..data.len() {
                let _ = AdsEventChange::try_from_slice(&data[..length]);
            }
            for i in 12..data.len() {
                let mut data = data.clone();
                data[i] = 0xFF;
                let _ = AdsEventChange::try_from_slice(&data);
                let _ = AdsEvent::try_list_from_slice(&data[12..]);
            }
        }
        assert!(AdsEventChange::try_from_slice(&message()[..100]).is_err());
    }
}
