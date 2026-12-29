pub mod dispatcher;
pub mod reader;
pub mod writer;

pub use super::AmsRequestDispatchKey;
pub use dispatcher::{
    AdsNotificationDispatcher, AmsRequestDispatcher, RouterNotificationDispatcher,
};
pub use reader::AmsResponseReader;
pub use writer::AmsRequestWriter;

/// The stack size of the reader and writer threads. In tests they used up to 24 KB, and a panic with
/// a backtrace needed more than 16 KB.
const STACK_SIZE: usize = 128 * 1024;
