-- Företagsformen, räkenskapsåren och händelserna för dem (spec 005, krav D20).
--
-- Datum är text som 2026-12-31 och tidpunkter UTC som 2026-12-22T13:00:00Z (krav D21). I SQLite
-- går en CHECK igenom när uttrycket är NULL, och date('skräp') är NULL, så jämförelsen görs med
-- IS. Längden behövs, eftersom date('-2026-01-01') IS '-2026-01-01' är sant. Månadens sista dag
-- skrivs med 'start of month', '+1 month', '-1 day' i stället för 'end of month', som kom i
-- SQLite 3.54.0, så att schemat fungerar likadant i en äldre sqlite3.

-- Exakt en rad: företagsformen, svaret på frågan om kalenderår för de former som har den, och om
-- räkenskapsåret måste vara kalenderår (krav E1–E5). Raden ändras inte så länge det finns ett
-- räkenskapsår (krav E6).
CREATE TABLE foretagsform (
    id         INTEGER PRIMARY KEY CHECK (id = 1),
    form       TEXT NOT NULL
               CHECK (form IN ('aktiebolag', 'handelsbolag', 'kommanditbolag',
                               'ekonomisk_forening', 'bostadsrattsforening', 'ideell_forening',
                               'stiftelse', 'samfallighetsforening', 'annan_juridisk_person')),
    svar       INTEGER CHECK (svar IN (0, 1)),
    kalenderar INTEGER NOT NULL CHECK (kalenderar IN (0, 1)),
    CHECK ((form IN ('handelsbolag', 'kommanditbolag', 'samfallighetsforening',
                     'annan_juridisk_person')) = (svar IS NOT NULL)),
    CHECK (kalenderar = coalesce(svar, 0))
) STRICT;

CREATE TRIGGER foretagsform_is_fixed_update
BEFORE UPDATE ON foretagsform
WHEN EXISTS (SELECT 1 FROM rakenskapsar)
BEGIN
    SELECT RAISE(ABORT, 'foretagsform does not change while a rakenskapsar exists');
END;

CREATE TRIGGER foretagsform_is_fixed_delete
BEFORE DELETE ON foretagsform
WHEN EXISTS (SELECT 1 FROM rakenskapsar)
BEGIN
    SELECT RAISE(ABORT, 'foretagsform does not change while a rakenskapsar exists');
END;

-- Ett räkenskapsår från och med start till och med slut (krav Y1). forsta markerar företagets
-- första räkenskapsår (BFL 3 kap. 3 §). stangt_at sätts en gång när året stängs (krav L2).
CREATE TABLE rakenskapsar (
    start     TEXT PRIMARY KEY CHECK (length(start) = 10 AND date(start) IS start),
    slut      TEXT NOT NULL CHECK (length(slut) = 10 AND date(slut) IS slut),
    forsta    INTEGER NOT NULL CHECK (forsta IN (0, 1)),
    stangt_at TEXT CHECK (stangt_at IS NULL
                          OR (length(stangt_at) = 20
                              AND strftime('%Y-%m-%dT%H:%M:%SZ', stangt_at) IS stangt_at)),
    -- Slutet är inte före starten (krav Y8).
    CHECK (slut >= start),
    -- Högst arton månader, för alla år (BFL 3 kap. 3 §, krav Y4 och Y8).
    CHECK (slut < date(start, 'start of month', '+18 months'))
) STRICT;

-- Åren följer direkt på varandra (krav Y8).
CREATE TRIGGER rakenskapsar_follows
BEFORE INSERT ON rakenskapsar
WHEN EXISTS (SELECT 1 FROM rakenskapsar)
     AND NEW.start IS NOT date((SELECT max(slut) FROM rakenskapsar), '+1 day')
BEGIN
    SELECT RAISE(ABORT, 'rakenskapsar starts the day after the latest one ends');
END;

-- Bara det första året i Maya kan vara företagets första räkenskapsår (krav Y8).
CREATE TRIGGER rakenskapsar_forsta_is_first
BEFORE INSERT ON rakenskapsar
WHEN NEW.forsta = 1 AND EXISTS (SELECT 1 FROM rakenskapsar)
BEGIN
    SELECT RAISE(ABORT, 'only the first rakenskapsar can be the forsta');
END;

-- Ett nytt år slutar den sista dagen i en månad (krav Y2 och Y4). En trigger och inte en CHECK,
-- eftersom ett förkortat sista år får sluta mitt i en månad, och då byts triggern.
CREATE TRIGGER rakenskapsar_ends_at_month_end
BEFORE INSERT ON rakenskapsar
WHEN NEW.slut IS NOT date(NEW.slut, 'start of month', '+1 month', '-1 day')
BEGIN
    SELECT RAISE(ABORT, 'rakenskapsar ends on the last day of a month');
END;

-- Ett nytt år är öppet.
CREATE TRIGGER rakenskapsar_starts_open
BEFORE INSERT ON rakenskapsar
WHEN NEW.stangt_at IS NOT NULL
BEGIN
    SELECT RAISE(ABORT, 'a new rakenskapsar is open');
END;

-- Start, slut och markeringen ändras inte (krav Y9).
CREATE TRIGGER rakenskapsar_period_is_permanent
BEFORE UPDATE OF start, slut, forsta ON rakenskapsar
BEGIN
    SELECT RAISE(ABORT, 'rakenskapsar.start, slut and forsta never change');
END;

-- Ett stängt år öppnas inte igen, och tidpunkten ändras inte (krav L2).
CREATE TRIGGER rakenskapsar_stays_closed
BEFORE UPDATE OF stangt_at ON rakenskapsar
WHEN OLD.stangt_at IS NOT NULL
BEGIN
    SELECT RAISE(ABORT, 'a closed rakenskapsar stays closed');
END;

-- Stängda år är alltid de äldsta (krav L1).
CREATE TRIGGER rakenskapsar_closes_in_order
BEFORE UPDATE OF stangt_at ON rakenskapsar
WHEN NEW.stangt_at IS NOT NULL
     AND EXISTS (SELECT 1 FROM rakenskapsar WHERE start < NEW.start AND stangt_at IS NULL)
BEGIN
    SELECT RAISE(ABORT, 'rakenskapsar closes after every earlier one');
END;

-- Bara det senaste året kan tas bort, och bara när det är öppet (krav Y10).
CREATE TRIGGER rakenskapsar_removes_only_latest_open
BEFORE DELETE ON rakenskapsar
WHEN OLD.stangt_at IS NOT NULL OR OLD.start IS NOT (SELECT max(start) FROM rakenskapsar)
BEGIN
    SELECT RAISE(ABORT, 'only the latest open rakenskapsar can be removed');
END;

-- Vad som hände med företagsformen eller ett räkenskapsår, när och av vem, med användarens namn
-- vid tillfället (krav H1). Raderna ändras och raderas aldrig (krav H2).
CREATE TABLE handelse (
    id        INTEGER PRIMARY KEY,
    kind      TEXT NOT NULL CHECK (kind IN ('foretagsform', 'skapat', 'stangt', 'borttaget')),
    form      TEXT,
    svar      INTEGER CHECK (svar IN (0, 1)),
    start     TEXT CHECK (start IS NULL OR (length(start) = 10 AND date(start) IS start)),
    slut      TEXT CHECK (slut IS NULL OR (length(slut) = 10 AND date(slut) IS slut)),
    forsta    INTEGER CHECK (forsta IN (0, 1)),
    at        TEXT NOT NULL
              CHECK (length(at) = 20 AND strftime('%Y-%m-%dT%H:%M:%SZ', at) IS at),
    user_id   INTEGER NOT NULL,
    user_name TEXT NOT NULL CHECK (length(user_name) >= 1),
    CHECK (CASE kind
               WHEN 'foretagsform' THEN form IS NOT NULL
                                        AND start IS NULL AND slut IS NULL AND forsta IS NULL
               ELSE form IS NULL AND svar IS NULL
                    AND start IS NOT NULL AND slut IS NOT NULL AND forsta IS NOT NULL
           END)
) STRICT;

CREATE TRIGGER handelse_is_permanent_update
BEFORE UPDATE ON handelse
BEGIN
    SELECT RAISE(ABORT, 'handelse rows never change');
END;

CREATE TRIGGER handelse_is_permanent_delete
BEFORE DELETE ON handelse
BEGIN
    SELECT RAISE(ABORT, 'handelse rows are never deleted');
END;
