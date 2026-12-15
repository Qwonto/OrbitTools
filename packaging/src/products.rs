// Fixed product metadata and hash-checked payloads, generated at compile time.
use crate::core::{Asset, Product};
include!(concat!(env!("OUT_DIR"), "/product.rs"));
