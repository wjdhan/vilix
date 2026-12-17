//! The macros that write a key, and the commands inherited from Helix.
//!
//! Keys are bound in [`crate::vim`]; there is no keymap here any more.

pub mod macros;

pub use crate::commands::MappableCommand;
