-- OAuth för MCP: registrerade klienter, godkännanden och tokens (krav D16–D18).
-- Alla tider är UTC enligt RFC 3339 med hela sekunder, som i 0002_login.sql.

-- En registrerad klient (krav C1–C6). Raden raderas aldrig och ändras aldrig (krav D17).
CREATE TABLE oauth_client (
    -- NanoID med 21 tecken ur A-Za-z0-9_- (krav C5).
    id            TEXT PRIMARY KEY
                  CHECK (length(id) = 21 AND id NOT GLOB '*[^A-Za-z0-9_-]*'),
    -- Namnet som klienten uppgav, rensat enligt C4. NULL om det saknas.
    name          TEXT CHECK (name IS NULL OR length(name) BETWEEN 1 AND 100),
    -- Adresserna som JSON-lista med 1 till 10 adresser (krav C2).
    redirect_uris TEXT NOT NULL CHECK (json_valid(redirect_uris)
                                       AND json_array_length(redirect_uris) BETWEEN 1 AND 10),
    created_at    TEXT NOT NULL
) STRICT;

CREATE TRIGGER oauth_client_is_permanent
BEFORE DELETE ON oauth_client
BEGIN
    SELECT RAISE(ABORT, 'oauth_client rows are never deleted');
END;

CREATE TRIGGER oauth_client_never_changes
BEFORE UPDATE ON oauth_client
BEGIN
    SELECT RAISE(ABORT, 'oauth_client rows never change');
END;

-- Ett godkännande: tillgången en användare har gett en klient (krav T1). Raden raderas aldrig,
-- så att den i efterhand visar vem som gav vilken klient tillgång och när. `passkey_id` har
-- ingen foreign key, eftersom passkeyn kan tas bort (krav D18).
CREATE TABLE oauth_grant (
    id           INTEGER PRIMARY KEY AUTOINCREMENT,
    user_id      INTEGER NOT NULL REFERENCES user_account (id),
    client_id    TEXT NOT NULL REFERENCES oauth_client (id),
    scope        TEXT NOT NULL,
    resource     TEXT NOT NULL,
    passkey_id   INTEGER NOT NULL,
    created_at   TEXT NOT NULL,
    last_used_at TEXT,
    ended_at     TEXT,
    end_reason   TEXT CHECK (end_reason IN (
                     'revoked',
                     'passkey_removed',
                     'code_reuse',
                     'refresh_reuse',
                     'client_logout',
                     'replaced',
                     'expired'
                 )),
    CHECK ((ended_at IS NULL) = (end_reason IS NULL))
) STRICT;

CREATE INDEX oauth_grant_by_user ON oauth_grant (user_id, client_id);
CREATE INDEX oauth_grant_by_passkey ON oauth_grant (passkey_id);

CREATE TRIGGER oauth_grant_is_permanent
BEFORE DELETE ON oauth_grant
BEGIN
    SELECT RAISE(ABORT, 'oauth_grant rows are never deleted');
END;

CREATE TRIGGER oauth_grant_identity_is_permanent
BEFORE UPDATE OF id, user_id, client_id, scope, resource, passkey_id, created_at ON oauth_grant
BEGIN
    SELECT RAISE(ABORT, 'oauth_grant only changes last_used_at, ended_at and end_reason');
END;

-- När och varför ett godkännande upphörde sätts en gång (krav D17).
CREATE TRIGGER oauth_grant_ends_once
BEFORE UPDATE OF ended_at, end_reason ON oauth_grant
WHEN OLD.ended_at IS NOT NULL
BEGIN
    SELECT RAISE(ABORT, 'oauth_grant.ended_at and end_reason are set once');
END;

-- En access token eller refresh token. Bara SHA-256-hashen sparas (krav T2). `used_at` är när
-- en refresh token byttes ut. Raden raderas när den har gått ut eller godkännandet har upphört
-- (krav T6).
CREATE TABLE oauth_token (
    token_hash BLOB PRIMARY KEY CHECK (length(token_hash) = 32),
    grant_id   INTEGER NOT NULL REFERENCES oauth_grant (id),
    kind       TEXT NOT NULL CHECK (kind IN ('access', 'refresh')),
    created_at TEXT NOT NULL,
    expires_at TEXT NOT NULL,
    used_at    TEXT CHECK (used_at IS NULL OR kind = 'refresh')
) STRICT;

CREATE INDEX oauth_token_by_grant ON oauth_token (grant_id);
CREATE INDEX oauth_token_by_expiry ON oauth_token (expires_at);
