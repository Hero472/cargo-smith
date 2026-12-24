
# Signs the login tokens. Required, at least 32 bytes: openssl rand -hex 32
JWT_SECRET={{jwt_secret}}

# The account accepted by features/auth/service.rs until you connect real users.
# Login is disabled while the password is empty.
DEV_USERNAME=admin
DEV_PASSWORD={{dev_password}}
