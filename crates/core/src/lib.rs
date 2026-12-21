//! commercerack-core: primitives shared by every crate. No I/O here.

pub mod address;
pub mod config;
pub mod error;
pub mod id;
pub mod money;

pub use address::Address;
pub use error::{Error, Result};
pub use id::{Id, new_id};
pub use money::{Currency, Money};
