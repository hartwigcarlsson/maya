-- Leverantörerna, deras betalkonton, händelserna och förslagen från AI-klienter (spec 007, krav
-- D30–D32 och D34).
--
-- Tidpunkter är UTC som 2026-12-25T12:00:00Z, med samma CHECK som i 0002. Text prövas som namnen i
-- 0003: utan blanksteg runt om, radbrytningar och styrtecken. Adressen får ha radbrytningar, som
-- alltid är LF. Kontrollsiffror, land och att ett betalkonto är förvalt när det finns några prövas
-- i maya-core. CHECK är spärren om något annat skulle skriva i filen.
--
-- När en leverantör tas bort (krav V17 och G17) raderas raderna i den här ordningen, i en
-- transaktion: betalkontona, leverantören, händelsernas fält, händelserna, förslagens fält och
-- sist förslagens motivering. Händelsen "borttagen" skrivs efter att de andra är borta.
-- Triggrarna stoppar en annan ordning.

-- En leverantör (krav V2–V9, V14–V16). Numret är leverantörsnumret, som Maya delar ut och som
-- aldrig ändras (krav V3).
CREATE TABLE leverantor (
    nummer                  INTEGER PRIMARY KEY CHECK (nummer >= 1),
    namn                    TEXT NOT NULL
                            CHECK (length(namn) BETWEEN 1 AND 200 AND namn = trim(namn)
                                   AND namn NOT GLOB '*[' || char(1) || '-' || char(31)
                                                     || char(127) || '-' || char(159)
                                                     || char(8232, 8233) || ']*'),
    land                    TEXT NOT NULL CHECK (land GLOB '[A-Z][A-Z]'),
    -- Tio siffror i Sverige, annars 1–30 tecken (krav V6 och V7).
    organisationsnummer     TEXT
                            CHECK (organisationsnummer IS NULL
                                   OR CASE land
                                          WHEN 'SE' THEN
                                              length(organisationsnummer) = 10
                                              AND organisationsnummer NOT GLOB '*[^0-9]*'
                                          ELSE
                                              length(organisationsnummer) BETWEEN 1 AND 30
                                              AND organisationsnummer = trim(organisationsnummer)
                                              AND organisationsnummer
                                                  NOT GLOB '*[' || char(1) || '-' || char(31)
                                                           || char(127) || '-' || char(159)
                                                           || char(8232, 8233) || ']*'
                                      END),
    -- Två bokstäver och 2–13 bokstäver och siffror (krav V9).
    momsregistreringsnummer TEXT
                            CHECK (momsregistreringsnummer IS NULL
                                   OR (length(momsregistreringsnummer) BETWEEN 4 AND 15
                                       AND momsregistreringsnummer GLOB '[A-Z][A-Z]*'
                                       AND momsregistreringsnummer NOT GLOB '*[^A-Z0-9]*')),
    adress                  TEXT
                            CHECK (adress IS NULL
                                   OR (length(adress) BETWEEN 1 AND 200
                                       AND adress = trim(adress, ' ' || char(10))
                                       AND adress NOT GLOB '*[' || char(1) || '-' || char(9)
                                                           || char(11) || '-' || char(31)
                                                           || char(127) || '-' || char(159)
                                                           || char(8232, 8233) || ']*')),
    postnummer              TEXT
                            CHECK (postnummer IS NULL
                                   OR (length(postnummer) BETWEEN 1 AND 20
                                       AND postnummer = trim(postnummer)
                                       AND postnummer NOT GLOB '*[' || char(1) || '-' || char(31)
                                                               || char(127) || '-' || char(159)
                                                               || char(8232, 8233) || ']*')),
    ort                     TEXT
                            CHECK (ort IS NULL
                                   OR (length(ort) BETWEEN 1 AND 100 AND ort = trim(ort)
                                       AND ort NOT GLOB '*[' || char(1) || '-' || char(31)
                                                        || char(127) || '-' || char(159)
                                                        || char(8232, 8233) || ']*')),
    epost                   TEXT
                            CHECK (epost IS NULL
                                   OR (length(epost) <= 254 AND epost GLOB '?*@?*'
                                       AND epost NOT GLOB '*[' || char(1) || '-' || char(32)
                                                          || char(127) || '-' || char(160)
                                                          || char(8232, 8233) || ']*')),
    betalningsvillkor       INTEGER CHECK (betalningsvillkor BETWEEN 0 AND 365),
    aktiv                   INTEGER NOT NULL CHECK (aktiv IN (0, 1))
) STRICT;

-- Samma land och organisationsnummer finns en gång, även när den ena är inaktiv (krav V8).
CREATE UNIQUE INDEX leverantor_organisationsnummer ON leverantor (land, organisationsnummer);

CREATE TRIGGER leverantor_nummer_is_permanent
BEFORE UPDATE OF nummer ON leverantor
BEGIN
    SELECT RAISE(ABORT, 'leverantor.nummer never changes');
END;

-- Ett betalkonto (krav V10–V13 och V22–V24). Med AUTOINCREMENT får ett nytt betalkonto aldrig ett
-- borttaget betalkontos id, så att en gammal flik inte träffar fel konto. Ett betalkonto som sätts
-- tillbaka när ett förslag ångras får sitt gamla id (krav G15).
CREATE TABLE leverantor_betalkonto (
    id             INTEGER PRIMARY KEY AUTOINCREMENT,
    leverantor     INTEGER NOT NULL REFERENCES leverantor (nummer),
    sort           TEXT NOT NULL CHECK (sort IN ('bankgiro', 'plusgiro', 'bankkonto', 'iban')),
    nummer         TEXT NOT NULL,
    clearingnummer TEXT
                   CHECK (clearingnummer IS NULL
                          OR clearingnummer GLOB '[0-9][0-9][0-9][0-9]'
                          OR clearingnummer GLOB '8[0-9][0-9][0-9][0-9]'),
    bic            TEXT
                   CHECK (bic IS NULL
                          OR (length(bic) IN (8, 11) AND bic NOT GLOB '*[^A-Z0-9]*')),
    forvalt        INTEGER NOT NULL CHECK (forvalt IN (0, 1)),
    CHECK (CASE sort
               WHEN 'bankgiro' THEN length(nummer) BETWEEN 7 AND 8
                                    AND nummer NOT GLOB '*[^0-9]*'
               WHEN 'plusgiro' THEN length(nummer) BETWEEN 2 AND 8
                                    AND nummer NOT GLOB '*[^0-9]*'
               WHEN 'bankkonto' THEN length(nummer) BETWEEN 2 AND 10
                                     AND nummer NOT GLOB '*[^0-9]*'
               ELSE length(nummer) BETWEEN 5 AND 34
                    AND nummer GLOB '[A-Z][A-Z][0-9][0-9]*'
                    AND nummer NOT GLOB '*[^A-Z0-9]*'
           END),
    CHECK ((sort = 'bankkonto') = (clearingnummer IS NOT NULL)),
    CHECK (bic IS NULL OR sort = 'iban')
) STRICT;

-- Samma betalkonto finns en gång på en leverantör (krav V22).
CREATE UNIQUE INDEX leverantor_betalkonto_once
ON leverantor_betalkonto (leverantor, sort, nummer, coalesce(clearingnummer, ''));

-- Högst ett förvalt betalkonto per leverantör (krav V23).
CREATE UNIQUE INDEX leverantor_betalkonto_forvalt ON leverantor_betalkonto (leverantor)
WHERE forvalt = 1;

CREATE TRIGGER leverantor_betalkonto_is_permanent
BEFORE UPDATE OF id, leverantor, sort, nummer, clearingnummer, bic ON leverantor_betalkonto
BEGIN
    SELECT RAISE(ABORT, 'leverantor_betalkonto never changes except forvalt');
END;

-- Ett förslag från en AI-klient om en leverantör (krav G11). Avsändaren är den som gällde när
-- förslaget skapades, och beslutet och ångrandet har var sina kolumner, som i tabellen forslag i
-- 0003. nummer är leverantörsnumret: för "andra" från början, och för "registrera" från att
-- förslaget godkänns. Ingen foreign key, eftersom leverantören kan tas bort. motivering är NULL
-- när innehållet har raderats (krav G17).
CREATE TABLE leverantorforslag (
    id               INTEGER PRIMARY KEY,
    typ              TEXT NOT NULL CHECK (typ IN ('registrera', 'andra')),
    nummer           INTEGER CHECK (nummer >= 1),
    motivering       TEXT CHECK (motivering IS NULL OR length(motivering) BETWEEN 1 AND 2000),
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
    CHECK (CASE typ
               WHEN 'andra' THEN nummer IS NOT NULL
               ELSE (nummer IS NOT NULL) = (status IN ('godkant', 'angrat'))
           END),
    -- Beslutets tre kolumner sätts tillsammans, och bara ett förslag som väntar saknar dem.
    CHECK ((beslut_at IS NULL) = (beslut_user_id IS NULL)
           AND (beslut_at IS NULL) = (beslut_user_name IS NULL)),
    CHECK ((status = 'vantar') = (beslut_at IS NULL)),
    -- Ångrandets tre kolumner sätts tillsammans, och bara på ett ångrat förslag.
    CHECK ((angrat_at IS NULL) = (angrat_user_id IS NULL)
           AND (angrat_at IS NULL) = (angrat_user_name IS NULL)),
    CHECK ((status = 'angrat') = (angrat_at IS NOT NULL))
) STRICT;

CREATE TRIGGER leverantorforslag_starts_waiting
BEFORE INSERT ON leverantorforslag
WHEN NEW.status IS NOT 'vantar' OR NEW.motivering IS NULL
BEGIN
    SELECT RAISE(ABORT, 'a new leverantorforslag is waiting and has a motivering');
END;

CREATE TRIGGER leverantorforslag_is_permanent_delete
BEFORE DELETE ON leverantorforslag
BEGIN
    SELECT RAISE(ABORT, 'leverantorforslag rows are never deleted');
END;

CREATE TRIGGER leverantorforslag_is_permanent_update
BEFORE UPDATE OF id, typ, at, user_id, user_name, grant_id, client_id, client_name
ON leverantorforslag
BEGIN
    SELECT RAISE(ABORT, 'leverantorforslag never changes except status, decision, nummer and motivering');
END;

-- Statusen går från väntar till godkänt eller avvisat och från godkänt till ångrat. Varje UPDATE av
-- statusen, beslutet eller ångrandet är ett sådant byte.
CREATE TRIGGER leverantorforslag_status_moves_forward
BEFORE UPDATE OF status, beslut_at, beslut_user_id, beslut_user_name, angrat_at, angrat_user_id,
                 angrat_user_name
ON leverantorforslag
WHEN NOT ((OLD.status = 'vantar' AND NEW.status IN ('godkant', 'avvisat'))
          OR (OLD.status = 'godkant' AND NEW.status = 'angrat'))
BEGIN
    SELECT RAISE(ABORT,
        'leverantorforslag.status goes from vantar to godkant or avvisat, and from godkant to angrat');
END;

-- Ett godkänt förslag behåller beslutet när det ångras.
CREATE TRIGGER leverantorforslag_decision_is_set_once
BEFORE UPDATE OF beslut_at, beslut_user_id, beslut_user_name ON leverantorforslag
WHEN OLD.beslut_at IS NOT NULL
     AND (NEW.beslut_at IS NOT OLD.beslut_at
          OR NEW.beslut_user_id IS NOT OLD.beslut_user_id
          OR NEW.beslut_user_name IS NOT OLD.beslut_user_name)
BEGIN
    SELECT RAISE(ABORT, 'leverantorforslag decision is set once');
END;

-- Leverantörsnumret sätts en gång, när en registrering godkänns.
CREATE TRIGGER leverantorforslag_nummer_is_set_once
BEFORE UPDATE OF nummer ON leverantorforslag
WHEN NEW.nummer IS NOT OLD.nummer
     AND NOT (OLD.nummer IS NULL AND OLD.status = 'vantar' AND NEW.status = 'godkant')
BEGIN
    SELECT RAISE(ABORT, 'leverantorforslag.nummer is set once, when a registrera is approved');
END;

-- Motiveringen töms när förslaget är beslutat och leverantören inte finns, och ändras aldrig
-- annars (krav G17).
CREATE TRIGGER leverantorforslag_motivering_is_only_emptied
BEFORE UPDATE OF motivering ON leverantorforslag
WHEN NEW.motivering IS NOT NULL
     OR OLD.status = 'vantar'
     OR EXISTS (SELECT 1 FROM leverantor WHERE nummer = OLD.nummer)
BEGIN
    SELECT RAISE(ABORT, 'leverantorforslag.motivering is only emptied, without a leverantor');
END;

-- En uppgift eller ett betalkonto i ett förslag, i ordning från 1 (krav G12). Värdet före är det
-- som gällde när förslaget skapades.
--
-- En uppgift har värdet före och efter som text, landet som landskod och betalningsvillkoret som
-- antalet dagar. Ett betalkonto har numret i fore eller efter, med id, sort, clearingnummer och
-- BIC i kolumnerna bredvid:
--   betalkonto_tillagt     efter, och i forvalt om betalkontot blev förvalt
--   betalkonto_borttaget   fore, och i forvalt om betalkontot var förvalt
--   betalkonto_forvalt     fore är det förra förvalda och efter det nya
-- Ett nytt betalkonto får sitt id när förslaget godkänns, så efter_id är NULL i ett tillägg, och i
-- betalkonto_forvalt när det nya betalkontot ska vara förvalt.
CREATE TABLE leverantorforslag_falt (
    forslag_id           INTEGER NOT NULL REFERENCES leverantorforslag (id),
    ordning              INTEGER NOT NULL CHECK (ordning >= 1),
    falt                 TEXT NOT NULL
                         CHECK (falt IN ('namn', 'land', 'organisationsnummer',
                                         'momsregistreringsnummer', 'adress', 'postnummer', 'ort',
                                         'epost', 'betalningsvillkor', 'betalkonto_tillagt',
                                         'betalkonto_borttaget', 'betalkonto_forvalt')),
    fore                 TEXT CHECK (fore IS NULL OR length(fore) BETWEEN 1 AND 254),
    fore_id              INTEGER,
    fore_sort            TEXT CHECK (fore_sort IN ('bankgiro', 'plusgiro', 'bankkonto', 'iban')),
    fore_clearingnummer  TEXT,
    fore_bic             TEXT,
    efter                TEXT CHECK (efter IS NULL OR length(efter) BETWEEN 1 AND 254),
    efter_id             INTEGER,
    efter_sort           TEXT CHECK (efter_sort IN ('bankgiro', 'plusgiro', 'bankkonto', 'iban')),
    efter_clearingnummer TEXT,
    efter_bic            TEXT,
    forvalt              INTEGER CHECK (forvalt IN (0, 1)),
    PRIMARY KEY (forslag_id, ordning),
    CHECK ((fore_sort IS 'bankkonto') = (fore_clearingnummer IS NOT NULL)),
    CHECK ((efter_sort IS 'bankkonto') = (efter_clearingnummer IS NOT NULL)),
    CHECK (fore_bic IS NULL OR fore_sort IS 'iban'),
    CHECK (efter_bic IS NULL OR efter_sort IS 'iban'),
    CHECK (CASE falt
               WHEN 'betalkonto_tillagt' THEN
                   fore IS NULL AND fore_id IS NULL AND fore_sort IS NULL
                   AND efter IS NOT NULL AND efter_sort IS NOT NULL
                   AND forvalt IS NOT NULL
               WHEN 'betalkonto_borttaget' THEN
                   fore IS NOT NULL AND fore_id IS NOT NULL AND fore_sort IS NOT NULL
                   AND efter IS NULL AND efter_id IS NULL AND efter_sort IS NULL
                   AND forvalt IS NOT NULL
               WHEN 'betalkonto_forvalt' THEN
                   fore IS NOT NULL AND fore_id IS NOT NULL AND fore_sort IS NOT NULL
                   AND efter IS NOT NULL AND efter_sort IS NOT NULL
                   AND forvalt IS NULL
               ELSE
                   (fore IS NOT NULL OR efter IS NOT NULL)
                   AND fore_id IS NULL AND fore_sort IS NULL
                   AND efter_id IS NULL AND efter_sort IS NULL AND forvalt IS NULL
           END)
) STRICT;

CREATE UNIQUE INDEX leverantorforslag_falt_once ON leverantorforslag_falt (forslag_id, falt)
WHERE falt NOT IN ('betalkonto_tillagt', 'betalkonto_borttaget', 'betalkonto_forvalt');

-- Fälten skrivs när förslaget skapas, och inte efter beslutet.
CREATE TRIGGER leverantorforslag_falt_while_waiting
BEFORE INSERT ON leverantorforslag_falt
WHEN EXISTS (SELECT 1 FROM leverantorforslag
             WHERE id = NEW.forslag_id AND status IS NOT 'vantar')
BEGIN
    SELECT RAISE(ABORT, 'leverantorforslag_falt is added while the leverantorforslag is waiting');
END;

CREATE TRIGGER leverantorforslag_falt_is_permanent_update
BEFORE UPDATE ON leverantorforslag_falt
BEGIN
    SELECT RAISE(ABORT, 'leverantorforslag_falt rows never change');
END;

-- Fälten finns kvar medan förslaget väntar och medan leverantören finns (krav G17).
CREATE TRIGGER leverantorforslag_falt_is_permanent_delete
BEFORE DELETE ON leverantorforslag_falt
WHEN EXISTS (SELECT 1 FROM leverantorforslag f
             WHERE f.id = OLD.forslag_id
                   AND (f.status = 'vantar'
                        OR EXISTS (SELECT 1 FROM leverantor l WHERE l.nummer = f.nummer)))
BEGIN
    SELECT RAISE(ABORT, 'leverantorforslag_falt rows are deleted only without a leverantor');
END;

-- Vad som hände med en leverantör, när och av vem, med användarens namn vid tillfället (krav H7).
-- Ingen foreign key till leverantor, eftersom "borttagen" finns kvar när leverantören är borta.
-- forslag_id är satt när ändringen kom från ett förslag. Med AUTOINCREMENT används ett id inte
-- igen, så att formuläret i en gammal flik inte pekar på fel händelse (krav V19).
CREATE TABLE leverantorhandelse (
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    typ        TEXT NOT NULL
               CHECK (typ IN ('registrerad', 'andrad', 'inaktiverad', 'aktiverad', 'borttagen')),
    nummer     INTEGER NOT NULL CHECK (nummer >= 1),
    forslag_id INTEGER REFERENCES leverantorforslag (id),
    at         TEXT NOT NULL
               CHECK (length(at) = 20 AND strftime('%Y-%m-%dT%H:%M:%SZ', at) IS at),
    user_id    INTEGER NOT NULL,
    user_name  TEXT NOT NULL CHECK (length(user_name) >= 1)
) STRICT;

CREATE TRIGGER leverantorhandelse_is_permanent_update
BEFORE UPDATE ON leverantorhandelse
BEGIN
    SELECT RAISE(ABORT, 'leverantorhandelse rows never change');
END;

-- Historiken raderas bara tillsammans med leverantören, och "borttagen" aldrig (krav D32).
CREATE TRIGGER leverantorhandelse_is_permanent_delete
BEFORE DELETE ON leverantorhandelse
WHEN OLD.typ = 'borttagen'
     OR EXISTS (SELECT 1 FROM leverantor WHERE nummer = OLD.nummer)
BEGIN
    SELECT RAISE(ABORT, 'leverantorhandelse rows are deleted only with the leverantor');
END;

-- En uppgift eller ett betalkonto som en händelse ändrade, i ordning från 1 (krav H7). Kolumnerna
-- är desamma som i leverantorforslag_falt, men ett betalkonto har alltid ett id.
CREATE TABLE leverantorhandelse_falt (
    handelse_id          INTEGER NOT NULL REFERENCES leverantorhandelse (id),
    ordning              INTEGER NOT NULL CHECK (ordning >= 1),
    falt                 TEXT NOT NULL
                         CHECK (falt IN ('namn', 'land', 'organisationsnummer',
                                         'momsregistreringsnummer', 'adress', 'postnummer', 'ort',
                                         'epost', 'betalningsvillkor', 'betalkonto_tillagt',
                                         'betalkonto_borttaget', 'betalkonto_forvalt')),
    fore                 TEXT CHECK (fore IS NULL OR length(fore) BETWEEN 1 AND 254),
    fore_id              INTEGER,
    fore_sort            TEXT CHECK (fore_sort IN ('bankgiro', 'plusgiro', 'bankkonto', 'iban')),
    fore_clearingnummer  TEXT,
    fore_bic             TEXT,
    efter                TEXT CHECK (efter IS NULL OR length(efter) BETWEEN 1 AND 254),
    efter_id             INTEGER,
    efter_sort           TEXT CHECK (efter_sort IN ('bankgiro', 'plusgiro', 'bankkonto', 'iban')),
    efter_clearingnummer TEXT,
    efter_bic            TEXT,
    forvalt              INTEGER CHECK (forvalt IN (0, 1)),
    PRIMARY KEY (handelse_id, ordning),
    CHECK ((fore_sort IS 'bankkonto') = (fore_clearingnummer IS NOT NULL)),
    CHECK ((efter_sort IS 'bankkonto') = (efter_clearingnummer IS NOT NULL)),
    CHECK (fore_bic IS NULL OR fore_sort IS 'iban'),
    CHECK (efter_bic IS NULL OR efter_sort IS 'iban'),
    CHECK (CASE falt
               WHEN 'betalkonto_tillagt' THEN
                   fore IS NULL AND fore_id IS NULL AND fore_sort IS NULL
                   AND efter IS NOT NULL AND efter_id IS NOT NULL AND efter_sort IS NOT NULL
                   AND forvalt IS NOT NULL
               WHEN 'betalkonto_borttaget' THEN
                   fore IS NOT NULL AND fore_id IS NOT NULL AND fore_sort IS NOT NULL
                   AND efter IS NULL AND efter_id IS NULL AND efter_sort IS NULL
                   AND forvalt IS NOT NULL
               WHEN 'betalkonto_forvalt' THEN
                   fore IS NOT NULL AND fore_id IS NOT NULL AND fore_sort IS NOT NULL
                   AND efter IS NOT NULL AND efter_id IS NOT NULL AND efter_sort IS NOT NULL
                   AND forvalt IS NULL
               ELSE
                   fore IS NOT efter
                   AND fore_id IS NULL AND fore_sort IS NULL
                   AND efter_id IS NULL AND efter_sort IS NULL AND forvalt IS NULL
           END)
) STRICT;

CREATE UNIQUE INDEX leverantorhandelse_falt_once ON leverantorhandelse_falt (handelse_id, falt)
WHERE falt NOT IN ('betalkonto_tillagt', 'betalkonto_borttaget', 'betalkonto_forvalt');

-- "borttagen" har inga uppgifter kvar, och att inaktivera och aktivera ändrar inga.
CREATE TRIGGER leverantorhandelse_falt_only_for_changes
BEFORE INSERT ON leverantorhandelse_falt
WHEN EXISTS (SELECT 1 FROM leverantorhandelse
             WHERE id = NEW.handelse_id AND typ NOT IN ('registrerad', 'andrad'))
BEGIN
    SELECT RAISE(ABORT, 'only registrerad and andrad have leverantorhandelse_falt');
END;

CREATE TRIGGER leverantorhandelse_falt_is_permanent_update
BEFORE UPDATE ON leverantorhandelse_falt
BEGIN
    SELECT RAISE(ABORT, 'leverantorhandelse_falt rows never change');
END;

CREATE TRIGGER leverantorhandelse_falt_is_permanent_delete
BEFORE DELETE ON leverantorhandelse_falt
WHEN EXISTS (SELECT 1 FROM leverantorhandelse h JOIN leverantor l ON l.nummer = h.nummer
             WHERE h.id = OLD.handelse_id)
BEGIN
    SELECT RAISE(ABORT, 'leverantorhandelse_falt rows are deleted only with the leverantor');
END;
