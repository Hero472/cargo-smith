//! Login. These routes are public; the server protects the other features.

mod controller;
pub mod model;
mod routes;
pub mod service;

pub use routes::init;
