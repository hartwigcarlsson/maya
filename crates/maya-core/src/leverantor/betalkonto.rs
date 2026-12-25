//! Betalkontona på en leverantör (krav V22–V24): de läggs till, görs till förvalda och tas bort,
//! men ändras aldrig. Har leverantören betalkonton är exakt ett förvalt.

use sqlx::SqliteConnection;

use super::{
    Andrat, Andring, Error, FieldErrors, Leverantor, Leverantorer, find, finish, log_andrat,
    nummer::{
        GiroError, IbanError, format_bankgiro, format_bankkonto, format_iban, format_plusgiro,
        is_personnummer, parse_bankgiro, parse_bankkontonummer, parse_bic, parse_clearingnummer,
        parse_iban, parse_plusgiro,
    },
};
use crate::{auth::UserId, organisation::OrganisationId};

/// Sorten på ett betalkonto (krav V22).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sort {
    Bankgiro,
    Plusgiro,
    Bankkonto,
    Iban,
}

impl Sort {
    pub const ALLA: [Self; 4] = [Self::Bankgiro, Self::Plusgiro, Self::Bankkonto, Self::Iban];

    /// Värdet i filen, i formuläret och i MCP.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Bankgiro => "bankgiro",
            Self::Plusgiro => "plusgiro",
            Self::Bankkonto => "bankkonto",
            Self::Iban => "iban",
        }
    }

    /// Sorten i löpande text.
    pub fn namn(self) -> &'static str {
        match self {
            Self::Iban => "IBAN",
            _ => self.as_str(),
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        Self::ALLA.into_iter().find(|sort| sort.as_str() == text)
    }
}

/// Ett betalkonto på en leverantör, med numren som de är sparade.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Betalkonto {
    pub id: i64,
    pub sort: Sort,
    pub nummer: String,
    /// Bara för ett bankkonto.
    pub clearingnummer: Option<String>,
    /// Bara för IBAN.
    pub bic: Option<String>,
    pub forvalt: bool,
}

impl Betalkonto {
    /// Numret som det visas: `991-2346`, `28 65 43-4`, `6789 1234567` eller i grupper om fyra
    /// (krav V10–V13).
    pub fn visat(&self) -> String {
        self.uppgifter().visat()
    }

    /// Sorten och numret i löpande text: `bankgiro 991-2346`.
    pub fn beskrivning(&self) -> String {
        self.uppgifter().beskrivning()
    }

    /// Om numret är ett personnummer, som [`NyttBetalkonto::is_personnummer`].
    pub fn is_personnummer(&self) -> bool {
        self.uppgifter().is_personnummer()
    }

    pub(super) fn uppgifter(&self) -> NyttBetalkonto {
        NyttBetalkonto {
            sort: self.sort,
            nummer: self.nummer.clone(),
            clearingnummer: self.clearingnummer.clone(),
            bic: self.bic.clone(),
        }
    }
}

/// Det som användaren har skrivit i fälten för ett betalkonto (krav W105).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BetalkontoInput {
    /// `None` när ingen sort är vald.
    pub sort: Option<Sort>,
    pub nummer: String,
    pub clearingnummer: String,
    pub bic: String,
}

impl BetalkontoInput {
    /// Inget är ifyllt, så leverantören registreras utan betalkonto.
    pub fn is_empty(&self) -> bool {
        self.sort.is_none()
            && [&self.nummer, &self.clearingnummer, &self.bic]
                .iter()
                .all(|text| text.trim().is_empty())
    }
}

/// Varför numret inte godtas (krav V10–V13, V22 och W91).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NummerError {
    Missing,
    Bankgiro(GiroError),
    Plusgiro(GiroError),
    /// Bankkontonumret har inte 2–10 siffror.
    Bankkonto,
    Iban(IbanError),
    /// Leverantören har redan betalkontot.
    Exists,
}

/// Varför clearingnumret inte godtas (krav V12).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClearingnummerError {
    Missing,
    Length,
    /// Ifyllt för en annan sort.
    OnlyBankkonto,
}

/// Varför BIC inte godtas (krav V13).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BicError {
    Length,
    /// Ifyllt för en annan sort.
    OnlyIban,
}

/// Felen i betalkontots fält.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BetalkontoErrors {
    /// Ingen sort är vald. De andra fälten prövas då inte.
    pub sort_missing: bool,
    pub nummer: Option<NummerError>,
    pub clearingnummer: Option<ClearingnummerError>,
    pub bic: Option<BicError>,
}

/// Varför ett betalkonto inte går att ändra (krav V24).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BetalkontoHinder {
    /// Leverantören har inget betalkonto med id:t, eller inte längre.
    Gone,
    /// Det förvalda tas bara bort när det är det enda.
    Forvalt,
}

/// Ett betalkonto som är läst och prövat men som inte har något id, med numren som de sparas.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NyttBetalkonto {
    pub sort: Sort,
    pub nummer: String,
    /// Bara för ett bankkonto.
    pub clearingnummer: Option<String>,
    /// Bara för IBAN.
    pub bic: Option<String>,
}

impl NyttBetalkonto {
    /// Om det är samma betalkonto, som det unika indexet i filen räknar det (krav V22). BIC
    /// skiljer inte två konton åt.
    pub(super) fn is(&self, konto: &Betalkonto) -> bool {
        self.is_same(&konto.uppgifter())
    }

    pub(super) fn is_same(&self, annat: &Self) -> bool {
        self.sort == annat.sort
            && self.nummer == annat.nummer
            && self.clearingnummer == annat.clearingnummer
    }

    /// Numret som det visas, som [`Betalkonto::visat`].
    pub fn visat(&self) -> String {
        match self.sort {
            Sort::Bankgiro => format_bankgiro(&self.nummer),
            Sort::Plusgiro => format_plusgiro(&self.nummer),
            Sort::Bankkonto => format_bankkonto(
                self.clearingnummer.as_deref().unwrap_or_default(),
                &self.nummer,
            ),
            Sort::Iban => format_iban(&self.nummer),
        }
    }

    /// Sorten och numret i löpande text: `bankgiro 991-2346`.
    pub fn beskrivning(&self) -> String {
        format!("{} {}", self.sort.namn(), self.visat())
    }

    /// Om numret är ett personnummer: Nordeas personkonto, som bankkonto med clearingnummer 3300
    /// eller 3782 eller som svenskt IBAN med bankkod 300 (krav M29 och M35).
    pub fn is_personnummer(&self) -> bool {
        match self.sort {
            Sort::Bankgiro | Sort::Plusgiro => false,
            Sort::Bankkonto => {
                matches!(self.clearingnummer.as_deref(), Some("3300" | "3782"))
                    && is_personnummer(&self.nummer)
            }
            Sort::Iban => {
                self.nummer.starts_with("SE")
                    && self.nummer.get(4..7) == Some("300")
                    && self.nummer.get(14..).is_some_and(is_personnummer)
            }
        }
    }
}

/// Läser och prövar alla fält på en gång (krav V10–V13 och W91).
pub(super) fn parse(input: &BetalkontoInput) -> Result<NyttBetalkonto, BetalkontoErrors> {
    let mut errors = BetalkontoErrors::default();
    let Some(sort) = input.sort else {
        errors.sort_missing = true;
        return Err(errors);
    };
    let text = &input.nummer;
    let nummer = if text.trim().is_empty() {
        Err(NummerError::Missing)
    } else {
        match sort {
            Sort::Bankgiro => parse_bankgiro(text).map_err(NummerError::Bankgiro),
            Sort::Plusgiro => parse_plusgiro(text).map_err(NummerError::Plusgiro),
            Sort::Bankkonto => parse_bankkontonummer(text).map_err(|_| NummerError::Bankkonto),
            Sort::Iban => parse_iban(text).map_err(NummerError::Iban),
        }
    };
    let clearingnummer = match (sort, input.clearingnummer.trim()) {
        (Sort::Bankkonto, "") => Err(ClearingnummerError::Missing),
        (Sort::Bankkonto, text) => parse_clearingnummer(text)
            .map(Some)
            .map_err(|_| ClearingnummerError::Length),
        (_, "") => Ok(None),
        _ => Err(ClearingnummerError::OnlyBankkonto),
    };
    let bic = match (sort, input.bic.trim()) {
        (_, "") => Ok(None),
        (Sort::Iban, text) => parse_bic(text).map(Some).map_err(|_| BicError::Length),
        _ => Err(BicError::OnlyIban),
    };
    match (nummer, clearingnummer, bic) {
        (Ok(nummer), Ok(clearingnummer), Ok(bic)) => Ok(NyttBetalkonto {
            sort,
            nummer,
            clearingnummer,
            bic,
        }),
        (nummer, clearingnummer, bic) => {
            errors.nummer = nummer.err();
            errors.clearingnummer = clearingnummer.err();
            errors.bic = bic.err();
            Err(errors)
        }
    }
}

impl Leverantorer {
    /// Lägger till ett betalkonto. Det första blir förvalt av sig självt, och ett annat blir det
    /// när `forvalt` är satt (krav V22 och V23).
    pub async fn add_betalkonto(
        &self,
        user: UserId,
        id: &OrganisationId,
        nummer: i64,
        input: &BetalkontoInput,
        forvalt: bool,
    ) -> Result<Andrat, Error> {
        let andrat = self
            .write(user, id, async |conn, utfor| {
                let leverantor = find(conn, nummer).await?.ok_or(Error::Gone)?;
                let fel = |betalkonto| {
                    Error::Fields(Box::new(FieldErrors {
                        betalkonto,
                        ..FieldErrors::default()
                    }))
                };
                let nytt = parse(input).map_err(fel)?;
                if leverantor.betalkonton.iter().any(|konto| nytt.is(konto)) {
                    return Err(fel(BetalkontoErrors {
                        nummer: Some(NummerError::Exists),
                        ..BetalkontoErrors::default()
                    }));
                }
                let andringar =
                    insert(conn, nummer, &leverantor.betalkonton, None, &nytt, forvalt).await?;
                finish(conn, leverantor, andringar, utfor).await
            })
            .await?;
        log_andrat(user, id, &andrat);
        Ok(andrat)
    }

    /// Gör betalkontot till förvalt i stället för det som är det (krav V23). Är det redan förvalt
    /// ändras inget.
    pub async fn set_forvalt(
        &self,
        user: UserId,
        id: &OrganisationId,
        nummer: i64,
        betalkonto: i64,
    ) -> Result<Andrat, Error> {
        let andrat = self
            .write(user, id, async |conn, utfor| {
                let leverantor = find(conn, nummer).await?.ok_or(Error::Gone)?;
                let konto = konto(&leverantor, betalkonto)?;
                let andringar = make_forvalt(conn, &leverantor.betalkonton, konto).await?;
                finish(conn, leverantor, andringar.into_iter().collect(), utfor).await
            })
            .await?;
        log_andrat(user, id, &andrat);
        Ok(andrat)
    }

    /// Tar bort betalkontot. Det förvalda går bara att ta bort när det är det enda (krav V24).
    pub async fn remove_betalkonto(
        &self,
        user: UserId,
        id: &OrganisationId,
        nummer: i64,
        betalkonto: i64,
    ) -> Result<Andrat, Error> {
        let andrat = self
            .write(user, id, async |conn, utfor| {
                let leverantor = find(conn, nummer).await?.ok_or(Error::Gone)?;
                let konto = konto(&leverantor, betalkonto)?;
                if konto.forvalt && leverantor.betalkonton.len() > 1 {
                    return Err(Error::Betalkonto(BetalkontoHinder::Forvalt));
                }
                let andring = delete(conn, konto).await?;
                finish(conn, leverantor, vec![andring], utfor).await
            })
            .await?;
        log_andrat(user, id, &andrat);
        Ok(andrat)
    }
}

/// Leverantörens betalkonto med id:t. Ett id från en annan leverantör finns inte här.
fn konto(leverantor: &Leverantor, id: i64) -> Result<&Betalkonto, Error> {
    leverantor
        .betalkonton
        .iter()
        .find(|konto| konto.id == id)
        .ok_or(Error::Betalkonto(BetalkontoHinder::Gone))
}

/// Sparar betalkontot bredvid `befintliga` och svarar med ändringarna, utan händelsen. Blir det
/// förvalt i stället för ett annat är det två ändringar. `id` är satt när ett borttaget betalkonto
/// sätts tillbaka (krav G15).
pub(super) async fn insert(
    conn: &mut SqliteConnection,
    leverantor: i64,
    befintliga: &[Betalkonto],
    id: Option<i64>,
    nytt: &NyttBetalkonto,
    forvalt: bool,
) -> Result<Vec<Andring>, Error> {
    let forra = befintliga.iter().find(|konto| konto.forvalt);
    let forvalt = forvalt || forra.is_none();
    // Högst ett är förvalt, så det förra släpps först.
    if let Some(forra) = forra.filter(|_| forvalt) {
        store_forvalt(conn, forra.id, false).await?;
    }
    let id = sqlx::query(
        "INSERT INTO leverantor_betalkonto
             (id, leverantor, sort, nummer, clearingnummer, bic, forvalt)
         VALUES (?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(id)
    .bind(leverantor)
    .bind(nytt.sort.as_str())
    .bind(&nytt.nummer)
    .bind(&nytt.clearingnummer)
    .bind(&nytt.bic)
    .bind(forvalt)
    .execute(conn)
    .await?
    .last_insert_rowid();
    let konto = Betalkonto {
        id,
        sort: nytt.sort,
        nummer: nytt.nummer.clone(),
        clearingnummer: nytt.clearingnummer.clone(),
        bic: nytt.bic.clone(),
        forvalt,
    };
    let mut andringar = vec![Andring::BetalkontoTillagt(konto.clone())];
    andringar.extend(forra.filter(|_| forvalt).map(|forra| byte(forra, &konto)));
    Ok(andringar)
}

/// Gör `konto` till förvalt och svarar med ändringen, utan händelsen. `None` när det redan är det.
pub(super) async fn make_forvalt(
    conn: &mut SqliteConnection,
    befintliga: &[Betalkonto],
    konto: &Betalkonto,
) -> Result<Option<Andring>, Error> {
    if konto.forvalt {
        return Ok(None);
    }
    let forra = befintliga
        .iter()
        .find(|konto| konto.forvalt)
        .ok_or_else(|| Error::Corrupt("betalkonton där inget är förvalt".to_owned()))?;
    store_forvalt(conn, forra.id, false).await?;
    store_forvalt(conn, konto.id, true).await?;
    Ok(Some(byte(forra, konto)))
}

/// Tar bort betalkontot och svarar med ändringen, utan händelsen. Den som anropar prövar V24.
pub(super) async fn delete(
    conn: &mut SqliteConnection,
    konto: &Betalkonto,
) -> Result<Andring, Error> {
    sqlx::query("DELETE FROM leverantor_betalkonto WHERE id = ?")
        .bind(konto.id)
        .execute(conn)
        .await?;
    Ok(Andring::BetalkontoBorttaget(konto.clone()))
}

fn byte(fore: &Betalkonto, efter: &Betalkonto) -> Andring {
    Andring::ForvaltBetalkonto {
        fore: Betalkonto {
            forvalt: false,
            ..fore.clone()
        },
        efter: Betalkonto {
            forvalt: true,
            ..efter.clone()
        },
    }
}

async fn store_forvalt(conn: &mut SqliteConnection, id: i64, forvalt: bool) -> Result<(), Error> {
    sqlx::query("UPDATE leverantor_betalkonto SET forvalt = ? WHERE id = ?")
        .bind(forvalt)
        .bind(id)
        .execute(conn)
        .await?;
    Ok(())
}

#[derive(sqlx::FromRow)]
struct Row {
    leverantor: i64,
    id: i64,
    sort: String,
    nummer: String,
    clearingnummer: Option<String>,
    bic: Option<String>,
    forvalt: bool,
}

/// Betalkontona med sin leverantörs nummer, för en leverantör eller för alla. Det förvalda först
/// och sedan i den ordning de lades till (krav W106).
pub(super) async fn read(
    conn: &mut SqliteConnection,
    leverantor: Option<i64>,
) -> Result<Vec<(i64, Betalkonto)>, Error> {
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT leverantor, id, sort, nummer, clearingnummer, bic, forvalt
         FROM leverantor_betalkonto
         WHERE ?1 IS NULL OR leverantor = ?1
         ORDER BY leverantor, forvalt DESC, id",
    )
    .bind(leverantor)
    .fetch_all(conn)
    .await?;
    rows.into_iter()
        .map(|row| {
            let sort = Sort::parse(&row.sort)
                .ok_or_else(|| Error::Corrupt(format!("en okänd sort {:?}", row.sort)))?;
            Ok((
                row.leverantor,
                Betalkonto {
                    id: row.id,
                    sort,
                    nummer: row.nummer,
                    clearingnummer: row.clearingnummer,
                    bic: row.bic,
                    forvalt: row.forvalt,
                },
            ))
        })
        .collect()
}
