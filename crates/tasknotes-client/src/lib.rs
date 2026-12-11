//! The desktop's side of an Account (batch 6, Ticket 03; ADR 0016–0018,
//! 0020): a Device Copy kept in step with the Account online
//! ([`session`]), the sign-in through the system browser ([`sign_in`]),
//! the device session in the keychain ([`keychain`]), and the one-time move
//! of the pre-Account data ([`moving`]).

pub mod keychain;
pub mod moving;
pub mod online;
pub mod remote;
pub mod session;
pub mod sign_in;
pub mod signed;
