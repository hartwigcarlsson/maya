-- Företagen och vilka användare som är kopplade till dem. Alla tider är UTC enligt RFC 3339
-- med hela sekunder, som i 0002_login.sql.

-- Ett registrerat företag. Raden raderas aldrig, och id, organisationsnummer, tidpunkt och
-- användare ändras aldrig (krav F7 och F9). Namnet får ändras i ett senare steg.
CREATE TABLE organisation (
    -- NanoID med 21 tecken ur A-Za-z0-9_- (krav F1).
    id                  TEXT PRIMARY KEY
                        CHECK (length(id) = 21 AND id NOT GLOB '*[^A-Za-z0-9_-]*'),
    -- Tio siffror utan bindestreck (krav N4). Unikt i Maya (krav F2).
    organisationsnummer TEXT NOT NULL UNIQUE
                        CHECK (length(organisationsnummer) = 10
                               AND organisationsnummer NOT GLOB '*[^0-9]*'),
    name                TEXT NOT NULL CHECK (length(name) BETWEEN 1 AND 200),
    registered_at       TEXT NOT NULL,
    registered_by       INTEGER NOT NULL REFERENCES user_account (id)
) STRICT;

CREATE TRIGGER organisation_is_permanent
BEFORE DELETE ON organisation
BEGIN
    SELECT RAISE(ABORT, 'organisation rows are never deleted');
END;

CREATE TRIGGER organisation_identity_is_permanent
BEFORE UPDATE OF id, organisationsnummer, registered_at, registered_by ON organisation
BEGIN
    SELECT RAISE(ABORT, 'organisation.id, organisationsnummer, registered_at and registered_by never change');
END;

-- En användare som är kopplad till ett företag (krav D9). Raden raderas aldrig och ändras
-- aldrig, så att den visar vem som har haft tillgång sedan när (krav F7 och F9).
CREATE TABLE organisation_user (
    organisation_id TEXT NOT NULL REFERENCES organisation (id),
    user_id         INTEGER NOT NULL REFERENCES user_account (id),
    created_at      TEXT NOT NULL,
    PRIMARY KEY (organisation_id, user_id)
) STRICT;

CREATE INDEX organisation_user_by_user ON organisation_user (user_id);

CREATE TRIGGER organisation_user_is_permanent
BEFORE DELETE ON organisation_user
BEGIN
    SELECT RAISE(ABORT, 'organisation_user rows are never deleted');
END;

CREATE TRIGGER organisation_user_never_changes
BEFORE UPDATE ON organisation_user
BEGIN
    SELECT RAISE(ABORT, 'organisation_user rows never change');
END;
