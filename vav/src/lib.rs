//! The .vav format. The decoder is safe Rust with no dependencies, and uses whole numbers only,
//! so every player shows exactly the picture the encoder saw. See docs/FORMAT.md.
pub mod block;
pub mod decoder;
#[cfg(feature = "encode")]
pub mod encoder;
pub mod entropy;
pub mod file;
pub mod filter;
pub mod frame;
mod learned;
pub mod syntax;
pub mod tables;
#[cfg(target_arch = "wasm32")]
mod wasm;

