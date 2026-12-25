//! A device's side of an Account (batch 6, Tickets 03 and 04; ADR 0016–0018,
//! 0020).
//!
//! Shared by the Mac app and the website: the rules that keep a Device Copy
//! in step with the Account ([`engine`]), how to speak to it ([`wire`]),
//! and what the window asks ([`window`], [`draft_images`]).
//!
//! The desktop's own: the threads and the HTTP client that drive the engine
//! ([`session`], [`remote`]), the sign-in through the system browser
//! ([`sign_in`]), the device session in the keychain ([`keychain`]), and
//! the one-time move of the pre-Account data ([`moving`]).

pub mod draft_images;
pub mod engine;
pub mod window;
pub mod wire;

#[cfg(not(target_arch = "wasm32"))]
pub mod keychain;
#[cfg(not(target_arch = "wasm32"))]
pub mod moving;
#[cfg(not(target_arch = "wasm32"))]
pub mod online;
#[cfg(not(target_arch = "wasm32"))]
pub mod remote;
#[cfg(not(target_arch = "wasm32"))]
pub mod session;
#[cfg(not(target_arch = "wasm32"))]
pub mod sign_in;
#[cfg(not(target_arch = "wasm32"))]
pub mod signed;
