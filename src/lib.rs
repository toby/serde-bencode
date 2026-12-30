//! This crate is a Rust library for using the [Serde](https://github.com/serde-rs/serde)
//! serialization framework with bencode data.
//!
//! # Examples
//!
//! ```
//! use serde_derive::{Serialize, Deserialize};
//!
//! #[derive(Serialize, Deserialize, PartialEq, Eq, Debug)]
//! struct Product {
//!     name: String,
//!     price: u32,
//! }
//!
//! fn main() -> Result<(), Box<dyn std::error::Error>> {
//!     let apple = Product {
//!         name: "Apple".to_string(),
//!         price: 130,
//!     };
//!
//!     let serialized = serde_bencode::to_string(&apple)?;
//!     
//!     // cspell:disable-next-line
//!     assert_eq!(serialized, "d4:name5:Apple5:pricei130ee".to_string());
//!
//!     let deserialized: Product = serde_bencode::from_str(&serialized)?;
//!
//!     assert_eq!(
//!         deserialized,
//!         Product {
//!             name: "Apple".to_string(),
//!             price: 130,
//!         }
//!     );
//!
//!     Ok(())
//! }
//! ```
//!
//! # How Rust types map to bencode
//!
//! Bencode only has four types: integers, byte strings, lists and dictionaries (see
//! [BEP 3](https://www.bittorrent.org/beps/bep_0003.html)). The other Rust types are mapped
//! onto those four:
//!
//! | Rust type | Bencode |
//! |---|---|
//! | `i8` to `i64`, `u8` to `u64`, `isize`, `usize` | Integer. |
//! | `bool` | The integer `1` or `0`. Any other integer is an error when deserializing. |
//! | `char` | Byte string with the UTF-8 encoding of the character. |
//! | `String`, `&str` | Byte string. Deserializing fails if the bytes are not valid UTF-8. |
//! | Bytes ([`serde_bytes`](https://docs.rs/serde_bytes)) | Byte string. |
//! | `Vec<T>`, tuples, arrays, tuple structs | List. A `Vec<u8>` without `serde_bytes` is a list of integers. |
//! | Structs, maps | Dictionary with the keys sorted as raw bytes. Map keys must be strings or bytes. |
//! | Newtype structs | The inner value. |
//! | Enums | A unit variant is its name as a byte string. Any other variant is a dictionary with one entry: the name and the content. |
//! | `Option<T>` | `Some(value)` is the value. `None` writes nothing. |
//! | `()`, unit structs | Nothing is written. |
//! | `f32`, `f64`, `i128`, `u128` | Not supported, serializing returns an error. |
//!
//! Some consequences of this mapping:
//!
//! - A struct field or map entry that is `None` is left out of the dictionary, and a missing
//!   `Option` field is read back as `None`. Anywhere else `None` and `()` cannot be read back:
//!   `vec![None, Some(1)]` is written as a list with one integer.
//! - Bencode integers have no size limit. This crate reads and writes the full range of `i64`
//!   and `u64`. An integer above `i64::MAX` can only be deserialized into an unsigned type:
//!   [`value::Value::Int`] holds an `i64` and returns an error for it. Many torrent clients
//!   also read integers as signed 64-bit numbers, so they may reject such values.

pub mod de;
pub mod error;
pub mod ser;
pub mod value;

pub use de::{from_bytes, from_str, Deserializer};
pub use error::{Error, Result};
pub use ser::{to_bytes, to_string, Serializer};
