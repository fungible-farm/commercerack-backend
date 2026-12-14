//! commercerack-core: primitives shared by every crate. No I/O here.

pub mod address;
pub mod config;
pub mod duration;
pub mod error;
pub mod id;
pub mod money;

pub use address::{Address, normalize_country, normalize_region};
pub use error::{Error, Result};
pub use id::{Id, new_id};
pub use money::{Currency, Money};
