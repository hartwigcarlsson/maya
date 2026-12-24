-- Kontoplanen, kontona, händelserna för dem och förslagen från AI-klienter (spec 006, krav D25).
--
-- Tidpunkter är UTC som 2026-12-23T12:00:00Z, med samma CHECK som i 0002 (krav D21 i spec 005).
-- Ett namn har 1–200 tecken utan blanksteg runt om, radbrytningar och styrtecken (krav J3).
-- length() räknar tecken i text. Styrtecknen är U+0001–U+001F, U+007F–U+009F och radskiljarna
-- U+2028 och U+2029. Namnen prövas också i maya-core, som tar bort blanksteg runt om innan de
-- sparas. CHECK är spärren om något annat skulle skriva i filen.

-- Kontoplanen: en rad med källan, urvalets version, antalet konton och när och av vem den
-- skapades (krav U11). Raden ändras och raderas aldrig (krav U12 och D28).
CREATE TABLE kontoplan (
    id            INTEGER PRIMARY KEY CHECK (id = 1),
    kalla         TEXT NOT NULL CHECK (length(kalla) BETWEEN 1 AND 200),
    urval_version INTEGER NOT NULL CHECK (urval_version >= 1),
    antal_konton  INTEGER NOT NULL CHECK (antal_konton >= 0),
    at            TEXT NOT NULL
                  CHECK (length(at) = 20 AND strftime('%Y-%m-%dT%H:%M:%SZ', at) IS at),
    user_id       INTEGER NOT NULL,
    user_name     TEXT NOT NULL CHECK (length(user_name) >= 1)
) STRICT;

CREATE TRIGGER kontoplan_has_one_row
BEFORE INSERT ON kontoplan
WHEN EXISTS (SELECT 1 FROM kontoplan)
BEGIN
    SELECT RAISE(ABORT, 'kontoplan has one row');
END;

CREATE TRIGGER kontoplan_is_permanent_update
BEFORE UPDATE ON kontoplan
BEGIN
    SELECT RAISE(ABORT, 'kontoplan never changes');
END;

CREATE TRIGGER kontoplan_is_permanent_delete
BEFORE DELETE ON kontoplan
BEGIN
    SELECT RAISE(ABORT, 'kontoplan is never deleted');
END;

-- Kontogrupperna i BAS 2026 med namnen enligt U6. De ändras och raderas aldrig (krav D28).
CREATE TABLE kontogrupp (
    nummer INTEGER PRIMARY KEY CHECK (nummer BETWEEN 10 AND 89),
    namn   TEXT NOT NULL
           CHECK (length(namn) BETWEEN 1 AND 200 AND namn = trim(namn)
                  AND namn NOT GLOB '*[' || char(1) || '-' || char(31) || char(127) || '-'
                                    || char(159) || char(8232, 8233) || ']*')
) STRICT;

CREATE TRIGGER kontogrupp_is_permanent_update
BEFORE UPDATE ON kontogrupp
BEGIN
    SELECT RAISE(ABORT, 'kontogrupp never changes');
END;

CREATE TRIGGER kontogrupp_is_permanent_delete
BEFORE DELETE ON kontogrupp
BEGIN
    SELECT RAISE(ABORT, 'kontogrupp is never deleted');
END;

-- Ett konto (krav J1, J2 och D26). Nummer, kontogrupp och om kontot kom från urvalet ändras
-- aldrig (krav J5). Namn och läge ändras, och kontot kan tas bort (krav J6 och J7).
CREATE TABLE konto (
    nummer       INTEGER PRIMARY KEY CHECK (nummer BETWEEN 1000 AND 8999),
    namn         TEXT NOT NULL
                 CHECK (length(namn) BETWEEN 1 AND 200 AND namn = trim(namn)
                        AND namn NOT GLOB '*[' || char(1) || '-' || char(31) || char(127) || '-'
                                          || char(159) || char(8232, 8233) || ']*'),
    aktiv        INTEGER NOT NULL CHECK (aktiv IN (0, 1)),
    kontogrupp   INTEGER NOT NULL REFERENCES kontogrupp (nummer),
    fran_urvalet INTEGER NOT NULL CHECK (fran_urvalet IN (0, 1))
) STRICT;

CREATE TRIGGER konto_identity_is_permanent
BEFORE UPDATE OF nummer, kontogrupp, fran_urvalet ON konto
BEGIN
    SELECT RAISE(ABORT, 'konto.nummer, kontogrupp and fran_urvalet never change');
END;

-- Ett förslag från en AI-klient (krav G1). Användaren, tillgången (oauth_grant.id), klientens id
-- och programmets namn (oauth_client.name, NULL utan namn) är de som gällde när förslaget
-- skapades (krav M25). Beslutet, godkänt eller avvisat, och ångrandet har var sina kolumner,
-- som sätts en gång tillsammans med statusbytet (krav G5).
CREATE TABLE forslag (
    id               INTEGER PRIMARY KEY,
    motivering       TEXT NOT NULL CHECK (length(motivering) BETWEEN 1 AND 2000),
    status           TEXT NOT NULL CHECK (status IN ('vantar', 'godkant', 'avvisat', 'angrat')),
    at               TEXT NOT NULL
                     CHECK (length(at) = 20 AND strftime('%Y-%m-%dT%H:%M:%SZ', at) IS at),
    user_id          INTEGER NOT NULL,
    user_name        TEXT NOT NULL CHECK (length(user_name) >= 1),
    grant_id         INTEGER NOT NULL,
    client_id        TEXT NOT NULL CHECK (length(client_id) BETWEEN 1 AND 100),
    client_name      TEXT CHECK (client_name IS NULL OR length(client_name) BETWEEN 1 AND 100),
    beslut_at        TEXT CHECK (beslut_at IS NULL
                                 OR (length(beslut_at) = 20
                                     AND strftime('%Y-%m-%dT%H:%M:%SZ', beslut_at) IS beslut_at)),
    beslut_user_id   INTEGER,
    beslut_user_name TEXT CHECK (beslut_user_name IS NULL OR length(beslut_user_name) >= 1),
    angrat_at        TEXT CHECK (angrat_at IS NULL
                                 OR (length(angrat_at) = 20
                                     AND strftime('%Y-%m-%dT%H:%M:%SZ', angrat_at) IS angrat_at)),
    angrat_user_id   INTEGER,
    angrat_user_name TEXT CHECK (angrat_user_name IS NULL OR length(angrat_user_name) >= 1),
    -- Beslutets tre kolumner sätts tillsammans, och bara ett förslag som väntar saknar dem.
    CHECK ((beslut_at IS NULL) = (beslut_user_id IS NULL)
           AND (beslut_at IS NULL) = (beslut_user_name IS NULL)),
    CHECK ((status = 'vantar') = (beslut_at IS NULL)),
    -- Ångrandets tre kolumner sätts tillsammans, och bara på ett ångrat förslag.
    CHECK ((angrat_at IS NULL) = (angrat_user_id IS NULL)
           AND (angrat_at IS NULL) = (angrat_user_name IS NULL)),
    CHECK ((status = 'angrat') = (angrat_at IS NOT NULL))
) STRICT;

CREATE TRIGGER forslag_starts_waiting
BEFORE INSERT ON forslag
WHEN NEW.status IS NOT 'vantar'
BEGIN
    SELECT RAISE(ABORT, 'a new forslag is waiting');
END;

CREATE TRIGGER forslag_is_permanent_delete
BEFORE DELETE ON forslag
BEGIN
    SELECT RAISE(ABORT, 'forslag rows are never deleted');
END;

CREATE TRIGGER forslag_is_permanent_update
BEFORE UPDATE OF id, motivering, at, user_id, user_name, grant_id, client_id, client_name
ON forslag
BEGIN
    SELECT RAISE(ABORT, 'forslag never changes except status and decision');
END;

-- Statusen går från väntar till godkänt eller avvisat och från godkänt till ångrat. Varje
-- UPDATE av statusen, beslutet eller ångrandet måste vara ett sådant byte, så att beslutets
-- kolumner inte kan sättas utan statusbyte och ett ångrat eller avvisat förslag ligger fast.
CREATE TRIGGER forslag_status_moves_forward
BEFORE UPDATE OF status, beslut_at, beslut_user_id, beslut_user_name, angrat_at, angrat_user_id,
                 angrat_user_name
ON forslag
WHEN NOT ((OLD.status = 'vantar' AND NEW.status IN ('godkant', 'avvisat'))
          OR (OLD.status = 'godkant' AND NEW.status = 'angrat'))
BEGIN
    SELECT RAISE(ABORT,
        'forslag.status goes from vantar to godkant or avvisat, and from godkant to angrat');
END;

-- Ett godkänt förslag behåller beslutet när det ångras.
CREATE TRIGGER forslag_decision_is_set_once
BEFORE UPDATE OF beslut_at, beslut_user_id, beslut_user_name ON forslag
WHEN OLD.beslut_at IS NOT NULL
     AND (NEW.beslut_at IS NOT OLD.beslut_at
          OR NEW.beslut_user_id IS NOT OLD.beslut_user_id
          OR NEW.beslut_user_name IS NOT OLD.beslut_user_name)
BEGIN
    SELECT RAISE(ABORT, 'forslag decision is set once');
END;

-- En ändring i ett förslag, i ordning från 1 (krav G1 och G2). Ett nummer står en gång per
-- förslag. Namnet finns för lägg till och byt namn.
CREATE TABLE forslag_andring (
    forslag_id INTEGER NOT NULL REFERENCES forslag (id),
    ordning    INTEGER NOT NULL CHECK (ordning BETWEEN 1 AND 100),
    typ        TEXT NOT NULL
               CHECK (typ IN ('lagg_till', 'byt_namn', 'inaktivera', 'aktivera', 'ta_bort')),
    nummer     INTEGER NOT NULL CHECK (nummer BETWEEN 1000 AND 8999),
    namn       TEXT
               CHECK (namn IS NULL
                      OR (length(namn) BETWEEN 1 AND 200 AND namn = trim(namn)
                          AND namn NOT GLOB '*[' || char(1) || '-' || char(31) || char(127) || '-'
                                            || char(159) || char(8232, 8233) || ']*')),
    PRIMARY KEY (forslag_id, ordning),
    UNIQUE (forslag_id, nummer),
    CHECK ((typ IN ('lagg_till', 'byt_namn')) = (namn IS NOT NULL))
) STRICT;

-- Ändringarna skrivs när förslaget skapas, och inte efter beslutet.
CREATE TRIGGER forslag_andring_while_waiting
BEFORE INSERT ON forslag_andring
WHEN EXISTS (SELECT 1 FROM forslag WHERE id = NEW.forslag_id AND status IS NOT 'vantar')
BEGIN
    SELECT RAISE(ABORT, 'forslag_andring is added while the forslag is waiting');
END;

CREATE TRIGGER forslag_andring_is_permanent_update
BEFORE UPDATE ON forslag_andring
BEGIN
    SELECT RAISE(ABORT, 'forslag_andring rows never change');
END;

CREATE TRIGGER forslag_andring_is_permanent_delete
BEFORE DELETE ON forslag_andring
BEGIN
    SELECT RAISE(ABORT, 'forslag_andring rows are never deleted');
END;

-- Vad som hände med kontoplanen, ett konto eller ett förslag, när och av vem, med användarens
-- namn vid tillfället (krav H4). Ingen foreign key till konto, eftersom kontot kan tas bort
-- (krav D27). forslag_id är satt när ändringen kom från ett förslag, och för händelserna om
-- förslaget självt. Raderna ändras och raderas aldrig (krav H5).
--
-- Typerna och kolumnerna de har:
--   kontoplan_skapad                                   inga
--   fran_urvalet, tillagt                              nummer, namn_efter, kontogrupp,
--                                                      fran_urvalet, aktiv
--   namn_andrat                                        nummer, namn_fore, namn_efter
--   inaktiverat, aktiverat                             nummer
--   borttaget                                          nummer, namn_fore, kontogrupp,
--                                                      fran_urvalet, aktiv (läget före)
--   forslag_skapat, forslag_godkant, forslag_avvisat,  forslag_id
--   forslag_angrat
CREATE TABLE kontohandelse (
    id           INTEGER PRIMARY KEY,
    typ          TEXT NOT NULL
                 CHECK (typ IN ('kontoplan_skapad', 'fran_urvalet', 'tillagt', 'namn_andrat',
                                'inaktiverat', 'aktiverat', 'borttaget', 'forslag_skapat',
                                'forslag_godkant', 'forslag_avvisat', 'forslag_angrat')),
    nummer       INTEGER CHECK (nummer IS NULL OR nummer BETWEEN 1000 AND 8999),
    namn_fore    TEXT
                 CHECK (namn_fore IS NULL
                        OR (length(namn_fore) BETWEEN 1 AND 200 AND namn_fore = trim(namn_fore)
                            AND namn_fore NOT GLOB '*[' || char(1) || '-' || char(31) || char(127) || '-'
                                                   || char(159) || char(8232, 8233) || ']*')),
    namn_efter   TEXT
                 CHECK (namn_efter IS NULL
                        OR (length(namn_efter) BETWEEN 1 AND 200 AND namn_efter = trim(namn_efter)
                            AND namn_efter NOT GLOB '*[' || char(1) || '-' || char(31) || char(127) || '-'
                                                    || char(159) || char(8232, 8233) || ']*')),
    kontogrupp   INTEGER CHECK (kontogrupp IS NULL OR kontogrupp BETWEEN 10 AND 89),
    fran_urvalet INTEGER CHECK (fran_urvalet IN (0, 1)),
    aktiv        INTEGER CHECK (aktiv IN (0, 1)),
    forslag_id   INTEGER REFERENCES forslag (id),
    at           TEXT NOT NULL
                 CHECK (length(at) = 20 AND strftime('%Y-%m-%dT%H:%M:%SZ', at) IS at),
    user_id      INTEGER NOT NULL,
    user_name    TEXT NOT NULL CHECK (length(user_name) >= 1),
    CHECK (CASE typ
               WHEN 'kontoplan_skapad' THEN
                   nummer IS NULL AND namn_fore IS NULL AND namn_efter IS NULL
                   AND kontogrupp IS NULL AND fran_urvalet IS NULL AND aktiv IS NULL
                   AND forslag_id IS NULL
               WHEN 'fran_urvalet' THEN
                   nummer IS NOT NULL AND namn_fore IS NULL AND namn_efter IS NOT NULL
                   AND kontogrupp IS NOT NULL AND fran_urvalet IS 1 AND aktiv IS 1
                   AND forslag_id IS NULL
               WHEN 'tillagt' THEN
                   nummer IS NOT NULL AND namn_fore IS NULL AND namn_efter IS NOT NULL
                   AND kontogrupp IS NOT NULL AND fran_urvalet IS NOT NULL AND aktiv IS NOT NULL
               WHEN 'namn_andrat' THEN
                   nummer IS NOT NULL AND namn_fore IS NOT NULL AND namn_efter IS NOT NULL
                   AND kontogrupp IS NULL AND fran_urvalet IS NULL AND aktiv IS NULL
               WHEN 'borttaget' THEN
                   nummer IS NOT NULL AND namn_fore IS NOT NULL AND namn_efter IS NULL
                   AND kontogrupp IS NOT NULL AND fran_urvalet IS NOT NULL AND aktiv IS NOT NULL
               WHEN 'inaktiverat' THEN
                   nummer IS NOT NULL AND namn_fore IS NULL AND namn_efter IS NULL
                   AND kontogrupp IS NULL AND fran_urvalet IS NULL AND aktiv IS NULL
               WHEN 'aktiverat' THEN
                   nummer IS NOT NULL AND namn_fore IS NULL AND namn_efter IS NULL
                   AND kontogrupp IS NULL AND fran_urvalet IS NULL AND aktiv IS NULL
               ELSE
                   forslag_id IS NOT NULL AND nummer IS NULL AND namn_fore IS NULL
                   AND namn_efter IS NULL AND kontogrupp IS NULL AND fran_urvalet IS NULL
                   AND aktiv IS NULL
           END)
) STRICT;

CREATE TRIGGER kontohandelse_is_permanent_update
BEFORE UPDATE ON kontohandelse
BEGIN
    SELECT RAISE(ABORT, 'kontohandelse rows never change');
END;

CREATE TRIGGER kontohandelse_is_permanent_delete
BEFORE DELETE ON kontohandelse
BEGIN
    SELECT RAISE(ABORT, 'kontohandelse rows are never deleted');
END;
