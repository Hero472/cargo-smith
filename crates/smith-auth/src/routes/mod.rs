//! Ready-made routes to register, log in and manage an account.

mod account;
mod answers;
mod email;
mod login;
pub mod login_required;
mod providers;
pub mod setup;
mod two_factor;

pub use login_required::LoginRequired;
pub use setup::AuthRoutes;

#[cfg(test)]
mod tests;
