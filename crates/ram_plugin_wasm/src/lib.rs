//! WebAssembly Component Model implementation for RAM plugins
//!
//! This crate provides the interface for implementing RAM plugins using
//! the WebAssembly Component Model. Plugins can be loaded dynamically at runtime
//! and provide custom instructions to the RAM virtual machine.

mod error;

#[expect(
    clippy::same_length_and_capacity,
    reason = "the lint fires inside wit-bindgen's generated code"
)]
pub mod bindings {
    wit_bindgen::generate!({
        world: "ram-plugin",
        path: "wit/ram-plugin.wit"
    });
}
