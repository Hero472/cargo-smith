# Environment Configuration
# Copy this file to '.env' and update the values with your actual configuration

# ==========================================
# JWT Authentication
# ==========================================
# Secret key for signing JWT tokens
# Generate a secure random key: openssl rand -base64 64
JWT_SECRET=your-super-secure-jwt-secret-key-change-this-in-production

# ==========================================
# Database
# ==========================================
# MongoDB connection string
DATABASE_URL=mongodb://localhost:27017
DATABASE_NAME=mydb