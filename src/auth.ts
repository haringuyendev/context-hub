import type { Database } from "bun:sqlite";

export type Role = "ba" | "dev" | "admin";
export type AuthUser = { id: number; name: string; role: Role };

export class HttpError extends Error {
  constructor(public status: number, message: string) {
    super(message);
  }
}

const ALPHABET = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";
const TOKEN_BODY_LEN = 32;
const ROLES: readonly string[] = ["ba", "dev", "admin"];

function generateToken(): string {
  // 248 = 62 * 4: rejecting bytes >= 248 keeps the distribution uniform.
  let body = "";
  while (body.length < TOKEN_BODY_LEN) {
    for (const b of crypto.getRandomValues(new Uint8Array(48))) {
      if (b < 248 && body.length < TOKEN_BODY_LEN) body += ALPHABET[b % 62];
    }
  }
  return "ch_" + body;
}

function hashToken(token: string): string {
  return new Bun.CryptoHasher("sha256").update(token).digest("hex");
}

export function createUser(db: Database, name: string, role: Role): { token: string } {
  if (!ROLES.includes(role)) throw new Error(`role không hợp lệ: ${role}`);
  const token = generateToken();
  try {
    db.query("INSERT INTO users(name, role, token_hash) VALUES (?, ?, ?)").run(name, role, hashToken(token));
  } catch (e) {
    if (String(e).includes("UNIQUE")) throw new Error(`user ${name} đã tồn tại`);
    throw e;
  }
  return { token };
}

/** Gives an active user a new token; the old one stops working at once. */
export function rotateToken(db: Database, name: string): { token: string } {
  const token = generateToken();
  const r = db.query("UPDATE users SET token_hash = ? WHERE name = ? AND revoked_at IS NULL").run(hashToken(token), name);
  if (r.changes === 0) throw new Error(`không có user ${name} đang hoạt động`);
  return { token };
}

export function revokeUser(db: Database, name: string): void {
  const r = db
    .query("UPDATE users SET revoked_at = strftime('%Y-%m-%dT%H:%M:%fZ','now') WHERE name = ? AND revoked_at IS NULL")
    .run(name);
  if (r.changes === 0) throw new Error(`không có user ${name} đang hoạt động`);
}

export function authenticate(db: Database, bearer: string): AuthUser | null {
  const raw = bearer.startsWith("Bearer ") ? bearer.slice(7) : bearer;
  const token = raw.trim();
  if (!/^ch_[A-Za-z0-9]{32}$/.test(token)) return null;
  const row = db
    .query("SELECT id, name, role FROM users WHERE token_hash = ? AND revoked_at IS NULL")
    .get(hashToken(token)) as AuthUser | null;
  return row ?? null;
}

export function requireRole(user: AuthUser, ...roles: Role[]): void {
  if (!roles.includes(user.role)) throw new HttpError(403, `role ${user.role} không được phép`);
}
