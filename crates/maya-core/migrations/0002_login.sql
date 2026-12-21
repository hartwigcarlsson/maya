-- Inloggning med passkeys: användare, passkeys, sessioner, engångskoder och kontots händelser.
-- Alla tider är UTC enligt RFC 3339 med hela sekunder, så att de går att jämföra som text.

-- En användare. Raden raderas aldrig och dess id ändras aldrig, eftersom senare loggar och
-- verifikat pekar på det (krav A1 och A4). AUTOINCREMENT gör att ett id aldrig återanvänds.
CREATE TABLE user_account (
    id          INTEGER PRIMARY KEY AUTOINCREMENT,
    user_handle TEXT NOT NULL UNIQUE,  -- WebAuthn user handle, en slumpad UUID v4
    email       TEXT NOT NULL UNIQUE CHECK (email = lower(email) AND length(email) <= 254),
    name        TEXT NOT NULL CHECK (length(name) BETWEEN 1 AND 100),
    created_at  TEXT NOT NULL
) STRICT;

CREATE TRIGGER user_account_is_permanent
BEFORE DELETE ON user_account
BEGIN
    SELECT RAISE(ABORT, 'user_account rows are never deleted');
END;

CREATE TRIGGER user_account_id_is_permanent
BEFORE UPDATE OF id ON user_account
BEGIN
    SELECT RAISE(ABORT, 'user_account.id never changes');
END;

-- En passkey. `data` är passkeyn som webauthn-rs sparar den, som JSON, med räknaren.
CREATE TABLE passkey (
    id            INTEGER PRIMARY KEY AUTOINCREMENT,
    user_id       INTEGER NOT NULL REFERENCES user_account (id),
    credential_id BLOB NOT NULL UNIQUE,
    data          TEXT NOT NULL,
    name          TEXT NOT NULL,
    created_at    TEXT NOT NULL,
    last_used_at  TEXT
) STRICT;

CREATE INDEX passkey_by_user ON passkey (user_id);

-- En inloggad webbläsare. Bara tokens SHA-256-hash sparas (krav I3). `passkey_id` blir NULL om
-- passkeyn tas bort från den här sessionen, som då får leva vidare (krav P8).
CREATE TABLE session (
    token_hash BLOB PRIMARY KEY,
    user_id    INTEGER NOT NULL REFERENCES user_account (id),
    passkey_id INTEGER REFERENCES passkey (id) ON DELETE SET NULL,
    created_at TEXT NOT NULL,
    expires_at TEXT NOT NULL
) STRICT;

CREATE INDEX session_by_passkey ON session (passkey_id);
CREATE INDEX session_by_expiry ON session (expires_at);

-- En engångskod. Bara kodens SHA-256-hash sparas (krav K2). `user_id` är NULL för en kod som
-- skapar ett nytt konto. Raderna raderas aldrig, så att de står kvar som spår.
CREATE TABLE registration_code (
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    code_hash  BLOB NOT NULL UNIQUE,
    user_id    INTEGER REFERENCES user_account (id),
    created_at TEXT NOT NULL,
    expires_at TEXT NOT NULL,
    used_at    TEXT,
    revoked_at TEXT  -- satt när en nyare kod för samma användare skapades (krav K6)
) STRICT;

CREATE TRIGGER registration_code_is_permanent
BEFORE DELETE ON registration_code
BEGIN
    SELECT RAISE(ABORT, 'registration_code rows are never deleted');
END;

-- Kontots händelser (krav I10). Tabellen kan bara få nya rader.
-- `user_id` är användaren som händelsen gäller, NULL för en kod till ett konto som inte finns än.
-- `actor_id` är den som gjorde ändringen, NULL när det är den som kör servern.
CREATE TABLE account_event (
    id                   INTEGER PRIMARY KEY AUTOINCREMENT,
    at                   TEXT NOT NULL,
    kind                 TEXT NOT NULL CHECK (kind IN (
                             'account_created',
                             'passkey_added',
                             'passkey_removed',
                             'registration_code_created',
                             'registration_code_used'
                         )),
    user_id              INTEGER REFERENCES user_account (id),
    actor_id             INTEGER REFERENCES user_account (id),
    -- Ingen foreign key, eftersom passkeyn kan tas bort. Namnet sparas för att kunna läsas efteråt.
    passkey_id           INTEGER,
    passkey_name         TEXT,
    -- För en ny passkey: om den kom till med en engångskod eller från en inloggad session.
    via                  TEXT CHECK (via IN ('registration_code', 'session')),
    registration_code_id INTEGER REFERENCES registration_code (id),
    CHECK ((kind = 'passkey_added') = (via IS NOT NULL))
) STRICT;

CREATE TRIGGER account_event_is_append_only_update
BEFORE UPDATE ON account_event
BEGIN
    SELECT RAISE(ABORT, 'account_event rows never change');
END;

CREATE TRIGGER account_event_is_append_only_delete
BEFORE DELETE ON account_event
BEGIN
    SELECT RAISE(ABORT, 'account_event rows are never deleted');
END;
