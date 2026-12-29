//! Template files embedded in the binary.

pub mod common {
    pub const CARGO_TOML: &str = include_str!("../../tpl/common/cargo_toml.tpl");
    pub const GITIGNORE: &str = include_str!("../../tpl/common/gitignore.tpl");

    pub mod env {
        pub const BASE: &str = include_str!("../../tpl/common/env/base.tpl");
        pub const ACCOUNTS: &str = include_str!("../../tpl/common/env/accounts.tpl");
        pub const JWT: &str = include_str!("../../tpl/common/env/jwt.tpl");
        pub const SESSION: &str = include_str!("../../tpl/common/env/session.tpl");
    }
}

pub mod modular {
    pub const MAIN: &str = include_str!("../../tpl/modular/main.tpl");
    pub const MAIN_AUTH: &str = include_str!("../../tpl/modular/main_auth.tpl");
    pub const LIB: &str = include_str!("../../tpl/modular/lib.tpl");
    pub const UTILS: &str = include_str!("../../tpl/modular/utils.tpl");
    pub const FEATURE_MOD: &str = include_str!("../../tpl/modular/feature_mod.tpl");

    pub mod server {
        pub const MOD: &str = include_str!("../../tpl/modular/server/mod_rs.tpl");
        pub const CONFIG: &str = include_str!("../../tpl/modular/server/config.tpl");
        pub const CORS: &str = include_str!("../../tpl/modular/server/cors.tpl");
        pub const CORS_SESSION: &str = include_str!("../../tpl/modular/server/cors_session.tpl");
        pub const SERVER: &str = include_str!("../../tpl/modular/server/server.tpl");
        pub const SERVER_JWT: &str = include_str!("../../tpl/modular/server/server_jwt.tpl");
        pub const SERVER_SESSION: &str =
            include_str!("../../tpl/modular/server/server_session.tpl");
    }

    pub mod auth {
        pub const MOD: &str = include_str!("../../tpl/modular/auth/mod_rs.tpl");
        pub const SERVICE: &str = include_str!("../../tpl/modular/auth/service.tpl");
        pub const MODEL: &str = include_str!("../../tpl/modular/auth/model.tpl");
        pub const ROLES: &str = include_str!("../../tpl/modular/auth/roles.tpl");
        pub const EMAILS: &str = include_str!("../../tpl/modular/auth/emails.tpl");
        pub const MAILER: &str = include_str!("../../tpl/modular/auth/mailer.tpl");

        pub mod jwt {
            pub const CONTROLLER: &str = include_str!("../../tpl/modular/auth/jwt/controller.tpl");
            pub const MODEL: &str = include_str!("../../tpl/modular/auth/jwt/model.tpl");
            pub const ROUTES: &str = include_str!("../../tpl/modular/auth/jwt/routes.tpl");
        }

        pub mod session {
            pub const CONTROLLER: &str =
                include_str!("../../tpl/modular/auth/session/controller.tpl");
            pub const SERVICE: &str = include_str!("../../tpl/modular/auth/session/service.tpl");
            pub const ROUTES: &str = include_str!("../../tpl/modular/auth/session/routes.tpl");
        }
    }

    pub mod feature {
        pub const MOD: &str = include_str!("../../tpl/modular/feature/mod_rs.tpl");
        pub const CONTROLLER: &str = include_str!("../../tpl/modular/feature/controller.tpl");
        pub const SERVICE: &str = include_str!("../../tpl/modular/feature/service.tpl");
        pub const MODEL: &str = include_str!("../../tpl/modular/feature/model.tpl");
        pub const ROUTES: &str = include_str!("../../tpl/modular/feature/routes.tpl");
    }
}
