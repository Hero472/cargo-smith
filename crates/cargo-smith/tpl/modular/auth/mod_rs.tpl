//! Registration, login, logout and email verification.

mod controller;
pub mod mailer;
pub mod model;
mod routes;
pub mod service;

pub use routes::init;
