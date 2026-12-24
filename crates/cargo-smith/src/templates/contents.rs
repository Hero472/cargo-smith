//! Template files embedded in the binary.

pub mod common {
    pub const CARGO_TOML: &str = include_str!("../../tpl/common/cargo_toml.tpl");
    pub const ENV: &str = include_str!("../../tpl/common/env.tpl");
    pub const ENV_AUTH: &str = include_str!("../../tpl/common/env_auth.tpl");
    pub const GITIGNORE: &str = include_str!("../../tpl/common/gitignore.tpl");
}

pub mod modular {
    pub const MAIN: &str = include_str!("../../tpl/modular/main.tpl");
    pub const LIB: &str = include_str!("../../tpl/modular/lib.tpl");
    pub const UTILS: &str = include_str!("../../tpl/modular/utils.tpl");
    pub const SERVER: &str = include_str!("../../tpl/modular/server.tpl");
    pub const SERVER_AUTH: &str = include_str!("../../tpl/modular/server_auth.tpl");
    pub const FEATURE_MOD: &str = include_str!("../../tpl/modular/feature_mod.tpl");

    pub mod auth {
        pub const MOD: &str = include_str!("../../tpl/modular/auth/mod_rs.tpl");
        pub const CONTROLLER: &str = include_str!("../../tpl/modular/auth/controller.tpl");
        pub const SERVICE: &str = include_str!("../../tpl/modular/auth/service.tpl");
        pub const MODEL: &str = include_str!("../../tpl/modular/auth/model.tpl");
        pub const ROUTES: &str = include_str!("../../tpl/modular/auth/routes.tpl");
    }

    pub mod feature {
        pub const MOD: &str = include_str!("../../tpl/modular/feature/mod_rs.tpl");
        pub const CONTROLLER: &str = include_str!("../../tpl/modular/feature/controller.tpl");
        pub const SERVICE: &str = include_str!("../../tpl/modular/feature/service.tpl");
        pub const MODEL: &str = include_str!("../../tpl/modular/feature/model.tpl");
        pub const ROUTES: &str = include_str!("../../tpl/modular/feature/routes.tpl");
    }
}
