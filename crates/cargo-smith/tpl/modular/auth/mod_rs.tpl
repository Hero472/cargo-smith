//! Registration, login, logout and email verification.

mod controller;
pub mod emails;
pub mod mailer;
pub mod model;
pub mod roles;
mod routes;
pub mod service;

pub use routes::init;
