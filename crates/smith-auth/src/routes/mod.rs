//! Ready-made routes to register, log in and manage an account.

mod account;
mod answers;
mod email;
mod login;
pub mod login_required;
mod providers;
#[allow(clippy::module_inception)]
pub mod routes;
mod two_factor;

pub use login_required::LoginRequired;
pub use routes::AuthRoutes;

#[cfg(test)]
mod tests;
