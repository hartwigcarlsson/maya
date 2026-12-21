-- Företagets egen fil, org/<id>.db. Den här tabellen säger vilket företag filen hör till,
-- även om filen kopieras eller byter namn (krav D12).

-- Exakt en rad, lika med raden i registret i maya.db. Id och organisationsnummer ändras aldrig,
-- och raden raderas aldrig. Namnet får ändras i ett senare steg.
CREATE TABLE organisation (
    id                  TEXT PRIMARY KEY
                        CHECK (length(id) = 21 AND id NOT GLOB '*[^A-Za-z0-9_-]*'),
    organisationsnummer TEXT NOT NULL
                        CHECK (length(organisationsnummer) = 10
                               AND organisationsnummer NOT GLOB '*[^0-9]*'),
    name                TEXT NOT NULL CHECK (length(name) BETWEEN 1 AND 200)
) STRICT;

CREATE TRIGGER organisation_has_one_row
BEFORE INSERT ON organisation
WHEN (SELECT count(*) FROM organisation) > 0
BEGIN
    SELECT RAISE(ABORT, 'organisation has exactly one row');
END;

CREATE TRIGGER organisation_is_permanent
BEFORE DELETE ON organisation
BEGIN
    SELECT RAISE(ABORT, 'organisation rows are never deleted');
END;

CREATE TRIGGER organisation_identity_is_permanent
BEFORE UPDATE OF id, organisationsnummer ON organisation
BEGIN
    SELECT RAISE(ABORT, 'organisation.id and organisationsnummer never change');
END;
