
# Signs the login tokens. Required, at least 32 bytes: openssl rand -hex 32
JWT_SECRET={{jwt_secret}}
# Who creates the tokens, and which app they are for. Other values are rejected, so a
# token for one app does not work in another. Changing them logs everyone out.
JWT_ISSUER={{crate_name}}
JWT_AUDIENCE={{crate_name}}
