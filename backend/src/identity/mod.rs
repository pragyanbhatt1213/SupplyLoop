mod password;
pub mod seed;
pub(crate) mod users;

use crate::error::ApiError;
use hmac::{Hmac, Mac};
use rand::{RngCore, rngs::OsRng};
use serde::Serialize;
use sha2::{Digest, Sha256};
use sqlx::{PgConnection, PgPool};
use uuid::Uuid;

type Result<T> = std::result::Result<T, ApiError>;
impl From<sqlx::Error> for ApiError {
    fn from(error: sqlx::Error) -> Self {
        match error.as_database_error().and_then(|e| e.code()).as_deref() {
            Some("40001" | "40P01") => Self::TransactionConflict,
            _ => Self::Database,
        }
    }
}

#[derive(Clone, Serialize)]
pub(crate) struct User {
    pub id: Uuid,
    pub email: String,
}
#[derive(Clone, Serialize)]
pub(crate) struct Organization {
    pub id: Uuid,
    pub name: String,
}
#[derive(Clone, Serialize)]
pub(crate) struct Bootstrap {
    pub user: User,
    pub organization: Organization,
    pub role: String,
    pub csrf_token: String,
}

#[derive(Clone)]
pub(crate) struct Token(String);
impl Token {
    fn generate() -> Self {
        let mut bytes = [0; 32];
        OsRng.fill_bytes(&mut bytes);
        Self(hex::encode(bytes))
    }
    pub fn parse(value: &str) -> Result<Self> {
        if value.len() != 64 || !value.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(ApiError::Session);
        }
        Ok(Self(value.to_owned()))
    }
    pub fn cookie_value(&self) -> &str {
        &self.0
    }
    fn digest(&self) -> Vec<u8> {
        Sha256::digest(self.0.as_bytes()).to_vec()
    }
    fn csrf_mac(&self) -> Hmac<Sha256> {
        let mut mac = Hmac::<Sha256>::new_from_slice(self.0.as_bytes()).expect("valid HMAC key");
        mac.update(b"SupplyLoop csrf v1");
        mac
    }
    pub fn verify_csrf(&self, supplied: &str) -> Result<()> {
        let mut bytes = [0; 32];
        hex::decode_to_slice(supplied, &mut bytes).map_err(|_| ApiError::Csrf)?;
        self.csrf_mac()
            .verify_slice(&bytes)
            .map_err(|_| ApiError::Csrf)
    }
}

pub(super) fn email(value: &str) -> Result<String> {
    let value = value.trim().to_ascii_lowercase();
    let Some((local, domain)) = value.split_once('@') else {
        return Err(ApiError::Invalid);
    };
    if local.is_empty()
        || domain.is_empty()
        || domain.contains('@')
        || value.len() > 254
        || !value.bytes().all(|b| b.is_ascii_graphic())
    {
        return Err(ApiError::Invalid);
    }
    Ok(value)
}

async fn insert_user(db: &mut PgConnection, email: &str, hash: &str) -> Result<Uuid> {
    sqlx::query_scalar("INSERT INTO users(email,password_hash) VALUES ($1,$2) ON CONFLICT(email) DO NOTHING RETURNING id")
        .bind(email).bind(hash).fetch_optional(db).await?.ok_or(ApiError::Conflict)
}

pub(crate) async fn register(
    pool: &PgPool,
    name: String,
    address: String,
    password: String,
) -> Result<(Bootstrap, Token)> {
    let name = name.trim();
    if name.is_empty() || name.len() > 160 {
        return Err(ApiError::Invalid);
    }
    let address = email(&address)?;
    let hash = password::hash(password).await?;
    let mut tx = pool.begin().await?;
    let org: Uuid = sqlx::query_scalar("INSERT INTO organizations(name) VALUES ($1) RETURNING id")
        .bind(name)
        .fetch_one(&mut *tx)
        .await?;
    let user = insert_user(&mut tx, &address, &hash).await?;
    sqlx::query("INSERT INTO memberships(organization_id,user_id,role) VALUES ($1,$2,'admin')")
        .bind(org)
        .bind(user)
        .execute(&mut *tx)
        .await?;
    let session = issue(&mut tx, org, user).await?;
    tx.commit().await?;
    Ok(session)
}

pub(crate) async fn login(
    pool: &PgPool,
    address: String,
    password: String,
) -> Result<(Bootstrap, Token)> {
    let address = email(&address).map_err(|_| ApiError::Login)?;
    if password.len() > 256 {
        return Err(ApiError::Login);
    }
    let stored: Option<String> =
        sqlx::query_scalar("SELECT password_hash FROM users WHERE email=$1")
            .bind(&address)
            .fetch_optional(pool)
            .await?;
    password::verify(password, stored.clone()).await?;
    let mut tx = pool.begin().await?;
    // Recheck credentials and membership after blocking password verification.
    let (user,org): (Uuid,Uuid) = sqlx::query_as("SELECT u.id,m.organization_id FROM users u JOIN memberships m ON m.user_id=u.id WHERE u.email=$1 AND u.password_hash=$2 ORDER BY m.organization_id LIMIT 1 FOR SHARE OF u,m")
        .bind(address).bind(stored).fetch_optional(&mut *tx).await?.ok_or(ApiError::Login)?;
    let session = issue(&mut tx, org, user).await?;
    tx.commit().await?;
    Ok(session)
}

pub(crate) const SESSION_SECONDS: i32 = 8 * 60 * 60;
async fn issue(db: &mut PgConnection, org: Uuid, user: Uuid) -> Result<(Bootstrap, Token)> {
    let token = Token::generate();
    sqlx::query("INSERT INTO sessions(token_hash,organization_id,user_id,expires_at) VALUES ($1,$2,$3,now()+make_interval(secs => $4))")
        .bind(token.digest()).bind(org).bind(user).bind(f64::from(SESSION_SECONDS)).execute(&mut *db).await?;
    Ok((context(db, &token).await?, token))
}

pub(crate) async fn context(db: &mut PgConnection, token: &Token) -> Result<Bootstrap> {
    let (user, email, org, name, role): (Uuid, String, Uuid, String, String) = sqlx::query_as(
        "SELECT u.id,u.email,o.id,o.name,m.role FROM sessions s
         JOIN memberships m USING(organization_id,user_id)
         JOIN users u ON u.id=m.user_id JOIN organizations o ON o.id=m.organization_id
         WHERE s.token_hash=$1 AND s.expires_at>clock_timestamp() FOR SHARE OF s,m",
    )
    .bind(token.digest())
    .fetch_optional(db)
    .await?
    .ok_or(ApiError::Session)?;
    Ok(Bootstrap {
        user: User { id: user, email },
        organization: Organization { id: org, name },
        role,
        csrf_token: hex::encode(token.csrf_mac().finalize().into_bytes()),
    })
}

pub(crate) async fn logout(pool: &PgPool, token: &Token) -> Result<()> {
    let result = sqlx::query("DELETE FROM sessions s USING memberships m WHERE s.token_hash=$1 AND s.expires_at>clock_timestamp() AND (s.organization_id,s.user_id)=(m.organization_id,m.user_id)")
        .bind(token.digest()).execute(pool).await?;
    if result.rows_affected() == 0 {
        return Err(ApiError::Session);
    }
    Ok(())
}
