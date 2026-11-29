//! Users and bearer tokens. A token is `ch_` + 32 alphanumerics, shown once and stored only as its SHA-256 hex.
use crate::Store;
use anyhow::{anyhow, bail, Result};
use rusqlite::OptionalExtension;
use sha2::{Digest, Sha256};
use std::fmt;
use std::str::FromStr;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    Ba,
    Dev,
    Admin,
}

impl Role {
    pub fn as_str(self) -> &'static str {
        match self {
            Role::Ba => "ba",
            Role::Dev => "dev",
            Role::Admin => "admin",
        }
    }
}

impl fmt::Display for Role {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for Role {
    type Err = anyhow::Error;
    fn from_str(s: &str) -> Result<Role> {
        match s {
            "ba" => Ok(Role::Ba),
            "dev" => Ok(Role::Dev),
            "admin" => Ok(Role::Admin),
            _ => Err(anyhow!("role không hợp lệ: {s}")),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct User {
    pub id: i64,
    pub name: String,
    pub role: Role,
}

/// An error that carries the HTTP status the server answers with (`downcast_ref::<HttpError>()` on an `anyhow::Error`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpError {
    pub status: u16,
    pub message: String,
}

impl HttpError {
    pub fn new(status: u16, message: impl Into<String>) -> HttpError {
        HttpError {
            status,
            message: message.into(),
        }
    }
}

impl fmt::Display for HttpError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for HttpError {}

const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";
const TOKEN_BODY_LEN: usize = 32;

fn generate_token() -> Result<String> {
    let mut body = String::with_capacity(TOKEN_BODY_LEN);
    while body.len() < TOKEN_BODY_LEN {
        let mut bytes = [0u8; 48];
        getrandom::fill(&mut bytes).map_err(|e| anyhow!("no random source: {e}"))?;
        for b in bytes {
            // 248 = 62 * 4: rejecting bytes >= 248 keeps the distribution uniform.
            if b < 248 && body.len() < TOKEN_BODY_LEN {
                body.push(ALPHABET[(b % 62) as usize] as char);
            }
        }
    }
    Ok(format!("ch_{body}"))
}

/// SHA-256 of the token as lowercase hex (the only form stored).
pub fn hash_token(token: &str) -> String {
    Sha256::digest(token.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Creates a user and returns its token (the only time it is visible).
pub fn create_user(store: &Store, name: &str, role: Role) -> Result<String> {
    let token = generate_token()?;
    store.write(|c| {
        match c.execute(
            "INSERT INTO users(name, role, token_hash) VALUES (?1, ?2, ?3)",
            rusqlite::params![name, role.as_str(), hash_token(&token)],
        ) {
            Ok(_) => Ok(()),
            Err(rusqlite::Error::SqliteFailure(e, _))
                if e.code == rusqlite::ErrorCode::ConstraintViolation =>
            {
                bail!("user {name} đã tồn tại")
            }
            Err(e) => Err(e.into()),
        }
    })?;
    Ok(token)
}

/// Gives an active user a new token; the old one stops working at once.
pub fn rotate_token(store: &Store, name: &str) -> Result<String> {
    let token = generate_token()?;
    let changed = store.write(|c| {
        Ok(c.execute(
            "UPDATE users SET token_hash = ?1 WHERE name = ?2 AND revoked_at IS NULL",
            rusqlite::params![hash_token(&token), name],
        )?)
    })?;
    if changed == 0 {
        bail!("không có user {name} đang hoạt động");
    }
    Ok(token)
}

/// True when an active user was revoked, false when there is none by that name.
pub fn revoke_user(store: &Store, name: &str) -> Result<bool> {
    let changed = store.write(|c| {
        Ok(c.execute("UPDATE users SET revoked_at = strftime('%Y-%m-%dT%H:%M:%fZ','now') WHERE name = ?1 AND revoked_at IS NULL", [name])?)
    })?;
    Ok(changed > 0)
}

fn token_shape() -> &'static regex::Regex {
    static RE: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    RE.get_or_init(|| regex::Regex::new(r"^ch_[A-Za-z0-9]{32}$").unwrap())
}

/// The active user a token (or a `Bearer <token>` header value) belongs to; a token not shaped `ch_` + 32 alphanumerics is none.
pub fn user_by_token(store: &Store, token: &str) -> Result<Option<User>> {
    let raw = token.strip_prefix("Bearer ").unwrap_or(token).trim();
    if !token_shape().is_match(raw) {
        return Ok(None);
    }
    let row = store.read(|c| {
        Ok(c.query_row(
            "SELECT id, name, role FROM users WHERE token_hash = ?1 AND revoked_at IS NULL",
            [hash_token(raw)],
            |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                ))
            },
        )
        .optional()?)
    })?;
    row.map(|(id, name, role)| {
        Ok(User {
            id,
            name,
            role: role.parse()?,
        })
    })
    .transpose()
}

pub fn require_role(user: &User, roles: &[Role]) -> Result<()> {
    if roles.contains(&user.role) {
        Ok(())
    } else {
        Err(HttpError::new(403, format!("role {} không được phép", user.role)).into())
    }
}
