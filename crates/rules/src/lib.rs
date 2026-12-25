//! commercerack-rules: business rules with one implementation for the server and the browser.
//! The server decides; a UI uses the same code (compiled to wasm) to offer only what will be accepted.
//! Keep it free of I/O, clocks, randomness and database types: it must build for `wasm32-unknown-unknown`
//! (`just rules-wasm`).

pub mod order;
pub mod price;
pub mod quote;
pub mod sheet;
pub mod variants;
