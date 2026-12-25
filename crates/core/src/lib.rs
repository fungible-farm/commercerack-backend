//! commercerack-core: primitives shared by every crate. No I/O here.

pub mod address;
pub mod config;
pub mod duration;
pub mod email;
pub mod error;
pub mod id;
pub mod money;
pub mod tags;

pub use address::{Address, normalize_country, normalize_region};
pub use email::normalize_email;
pub use error::{Error, Result};
pub use id::{Id, new_id};
pub use money::{Currency, Money};
pub use tags::normalize_tags;
