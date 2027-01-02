# Changelog

All crates in this repository have the same version. Until version 1.0, each release can have breaking
changes.

## Unreleased

### Breaking changes

**`tcads-serde`**

- A map, such as JSON or a `Value`, has to name every field of a struct or function block. Otherwise you get
  the new `Error::MissingField`. Before, the missing fields of a struct were overwritten with zeros without
  an error. A union still needs only one field.

**`tcads-core`**

- `AdsMethodParamFlags::ATTRIBUTES` is now `0x40`, as in TwinCAT. Before, the attributes of method parameters
  were never read.
- `AdsTypeFlags::VARIANT` is now `0x40000000`, as in TwinCAT. The old value, `0x10000000`, is now
  `DEREF_TYPE_ITEM`, with the method `has_deref_infos`.
- `AdsTypeInfo`, `AdsSymbolInfo`, their parts and their iterators need the encoding of the PLC, because TwinCAT
  3.1.4026 stores names and comments as UTF-8. `AdsRuntime` does this for you. If you read the descriptions
  yourself, ask the PLC for it:

  ```rust
  // Before
  AdsTypeInfoIterator::new(&data)
  // Now, with the `AdsSymbolUploadInfo` of the PLC
  AdsTypeInfoIterator::new(&data, upload_info.text_encoding())
  ```

  `to_vec` needs it too. `wire_size` and the conversions with `try_from` are gone for these types.

**`tcads-server`**

- A request that your code doesn't answer gets the error `AdsErrDeviceSrvNotSupp`, as with Beckhoff's .NET
  library. Before, it was `AdsErrDeviceAborted`, which now means that the server shut down or that `ok` returned
  an error.
- Errors are now in the data of the response, as TwinCAT sends them. Before, they were in the ADS header. This
  only matters to programs that read the frames themselves. With `tcads-core`, `result` returns the error, no
  longer `ProtocolError::HeaderError`.

**`tcads-client`**

- Missing registry keys, registry values and programs have their own errors: `RegistryKeyNotFound`,
  `RegistryValueNotFound` and `ProgramNotFound`. Before, they were `ErrInternal` or `ErrNoRtime`, with
  texts such as "No real time".

### New

- A `STRING` that is marked as UTF-8 in the PLC code, with `{attribute 'TcEncoding' := 'UTF-8'}`, is read and
  written as UTF-8. Before, characters such as `ü` were wrong, without an error. This also works for struct
  fields, arrays and methods, and if the whole PLC project is set to UTF-8. Text that is not valid UTF-8
  gives the new `Error::InvalidUtf8`.
- `tcads-core` has `AdsStringEncoding`, and `string_encoding` for symbols, fields, methods and parameters.
- `tcads-serde` has `from_bytes_with` and `to_bytes_with`, where you choose the encoding.
- `rpc` can call methods with pointers. With the attribute `TcRpcLengthIs`, you pass or get a list, such as
  `(3u32, vec![1, 2, 30])`. Without it, the PLC takes one value. If the PLC wants an address instead of
  values, you get the new `Error::AddressExpected`, and nothing is sent.
- You can create PLC types and variables from Rust types, for example to test without a PLC or to write a server
  with its own variables. `#[derive(AdsType)]` describes a PLC type with a Rust struct or enum. In `tcads`, turn
  on the feature `derive`. The guide [Creating PLC types and variables](docs/creating-types.md) explains it.
- The new crate `tcads-derive` contains the macros of `tcads`.
- `#[ads_methods]` on an `impl` block describes its functions as methods of a function block, including lists
  with `TcRpcLengthIs`.
- `tcads-core` has `AdsType`, `AdsMethods`, `AdsTypeSet` and `AdsSymbolSet` for this, and
  `IndexGroup::PLC_DATA_BITS`.
- `AdsTmcFile` loads the types and variables of a PLC project from its `.tmc` file, for example to write a server
  that stands in for the PLC. Turn on the feature `tmc` of `tcads` or `tcads-core`.
- `AdsDeviceRouter` in `tcads-server` calls an async function for each index group and offset, so you don't need
  one big `match`. It answers sum commands, converts values and sends notifications. `Variable` shares a value with
  clients, and layers run code around the functions. Turn on the feature `routing` of `tcads` or `tcads-server`.

### Fixes

- `LTIME` can be read and written on 32-bit PLCs.
- `find_files` works on Beckhoff RT Linux and TwinCAT/BSD. On Windows CE, it searches in the right folder.
- `get_os_version` works on user mode runtimes, Beckhoff RT Linux and TwinCAT/BSD.
- Reading many variables for the first time at once no longer makes the PLC run out of memory.
- A `REFERENCE TO` variable can be read and written after `preload`.
- An attribute with a character such as `°`, for example `{attribute 'unit' := '°C'}`, no longer gives an error
  for types and methods, and what follows it is no longer wrong or missing.
- `AdsRuntime` reads names, comments and attributes as UTF-8 if the PLC sends them so, as TwinCAT 3.1.4026 does.
  Before, `°C` became `Â°C`.
- Broken descriptions of types and symbols give an error. Before, some made the program panic, and a list with a
  wrong length could go on forever.
- `to_vec` of an `AdsTypeInfo` returns the bytes that the PLC sent. Before, enums with comments, methods with a
  character such as `ä`, and some rare parts came out wrong.
- `AdsRefactorInfo` reads the number of renames and the names after the first one correctly.
- `rpc` no longer sends the values of an array where the PLC wants an address: a `REFERENCE TO ARRAY`, or an
  array in `VAR_IN_OUT`. You get `Error::AddressExpected` and nothing is sent. Before, the PLC refused most of
  these calls, but used the values as an address if they had the same size. An array type with a name of its
  own works.
- Programs with Beckhoff's .NET client can subscribe to variables of a `tcads-server`. Before, they got
  `AdsErrDeviceInvalidParm`.

## 0.3.0-alpha.1

`tcads-server` now has notifications, sum commands and a Tokio version, and `tcads-client` has eight new
clients. All READMEs and guides are rewritten.

### Breaking changes

**`tcads-server`**

- `AdsRequest` has named fields:

  ```rust
  // Before
  AdsRequest::Read(index_group, index_offset, length, responder) => { /* ... */ }
  // Now
  AdsRequest::Read { index_group, responder, .. } => { /* ... */ }
  ```

- `AdsRequest::DeleteNotification` is gone. The server answers these requests itself, and you get
  `AdsRequest::NotificationClosed`.

**`tcads-client`**

- `add_notification` and the functions for several notifications return a `NotificationReceiver` instead of
  a channel `Receiver`. It holds 10,000 values, then drops the oldest. `missed` tells you how many, and
  `set_limit` changes the number.
- Values for `write_multi_values` must be `Sync`.
- On Beckhoff RT Linux and TwinCAT/BSD, `connect` returns errors of the Unix domain socket, such as
  "Permission denied". Before, it tried TCP after any error. Now it does so only if the socket doesn't exist
  or refuses the connection.

**`tcads-core`**

- `Guid::random` and the `rand` feature are gone. Use `Guid::from_random_bytes` with random bytes from a
  crate such as `getrandom` or `rand`.
- Parsing a response returns `ProtocolError::HeaderError` if its ADS header has an error, for example
  because the router couldn't deliver the request.
- Some `AdsSystemStateFlags` had wrong numbers, and `Bc` and `Bx` of `AdsTargetType` were swapped. Check your
  code if you use the raw numbers.

**`tcads-serde`**

- Writing a character to a `STRING` that it can't hold returns `Error::UnsupportedCharacter`. Before, it was
  written as a code, such as `&#26085;`.

**`tcads-io`**

- `incoming` returns an error if the connection ends in the middle of a frame. Before, it ended as if the
  connection was closed normally.

**Error types**

- The error types of `tcads-client`, `tcads-core`, `tcads-serde` and `tcads-server` have new variants. If you
  match all of them, add a `_` arm.

### New

**`tcads-server`**

- Notifications, with `Notifier` for one subscription and `NotificationBatch` for several
- Sum commands
- `devices::tokio::AdsDevice`, for async programs
- `ShutdownToken`, and a shutdown when the `AdsDevice` is dropped
- Limits for the requests and values that wait, so that a client can't fill the memory

**`tcads-client`**

- New clients:

  | Client                                 | For                                                    |
  |----------------------------------------|--------------------------------------------------------|
  | `AdsRouter`                            | The ports, connections and memory of the AMS router    |
  | `AdsRealtime`, `AdsTask`               | The load and times of the real-time core and its tasks |
  | `AdsEventLogger`                       | The messages and alarms of the TwinCAT 3 EventLogger   |
  | `AdsAmsLogger`                         | Recording ADS traffic                                  |
  | `AdsIo`, `AdsEtherCatMaster`, `AdsCoe` | I/O and EtherCAT devices                               |

  `AdsIo` and `AdsEtherCatMaster` were only tested in simulation, and `AdsCoe` was not tested with an
  EtherCAT slave.
- `AdsSystemService` can find and hash files, read the network adapters, the environment variables and the
  time zone, and read and change routes and the Windows registry.
- `AdsRuntime` can count online changes and subscribe to them.
- `AdsLicense` can check a single license.
- `AdsNotification` has public fields, so you can write `AdsNotification { timestamp, value, .. }`.

**Other crates**

- `AmsFrame::try_from_slice` parses a frame from bytes.
- `AdsString` can be parsed from a text with `parse`.
- An `f64` is rounded when you write it to a `REAL`. Before, it was an error if the value didn't fit exactly.
- Frames can have up to 64 MiB of data instead of 4 MiB.

### Fixed

- A request that times out no longer breaks the connection when its response arrives late.
- Responses no longer get lost when a program sends hundreds of requests at once. The Tokio client has at
  most 256 on their way, and the others wait.
- A request that times out before it is sent is not sent later.
- Requests that never get a response no longer use up memory.
- Whole function blocks and arrays with two dimensions are read and written correctly.
- Clones of an `AdsRuntime` share their symbol cache, and the cache ignores upper and lower case.
- The connection closes when the last clone of an `AdsDevice` is dropped.
- Several subscriptions in one request no longer lose their first values.
- A subscription ends for the receiver too when the device ends it.
- The async readers no longer lose a frame that was only partly read.
- Enum values without a name can be read as numbers.
- `write_multi_values` can be used in spawned tasks and web handlers.

### Faster

- Requests, responses and notifications that wait are sent together.
- `AdsRuntime` gets the description and the handle of a variable with one request.
- `tcads-serde` remembers where the fields of a struct are.
