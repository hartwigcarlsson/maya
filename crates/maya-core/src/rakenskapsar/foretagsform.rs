//! Företagsformerna och frågan om räkenskapsåret måste vara kalenderår (krav E1–E5, BFL 3 kap.
//! 1 §).

/// En företagsform. Enskild firma finns inte (beslut B1 i spec 003).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Form {
    Aktiebolag,
    Handelsbolag,
    Kommanditbolag,
    EkonomiskForening,
    Bostadsrattsforening,
    IdeellForening,
    Stiftelse,
    Samfallighetsforening,
    AnnanJuridiskPerson,
}

/// Frågan som avgör om räkenskapsåret måste vara kalenderår, med hjälptexten under den (krav
/// E3, E4 och W60).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Question {
    pub text: &'static str,
    pub hint: &'static str,
}

const PERSON: Question = Question {
    text: "Ska en fysisk person beskattas för hela eller en del av bolagets inkomst?",
    hint: "Svarar du ja måste räkenskapsåret vara kalenderår.",
};

const DELAGARE_HINT: &str = "Det gäller de flesta vägsamfälligheter, gemensamhetsanläggningar, \
                             viltvårdsområden och fiskevårdsområden. Svarar du ja måste \
                             räkenskapsåret vara kalenderår.";

impl Form {
    /// Alla former i ordningen i E1.
    pub const ALL: [Form; 9] = [
        Form::Aktiebolag,
        Form::Handelsbolag,
        Form::Kommanditbolag,
        Form::EkonomiskForening,
        Form::Bostadsrattsforening,
        Form::IdeellForening,
        Form::Stiftelse,
        Form::Samfallighetsforening,
        Form::AnnanJuridiskPerson,
    ];

    /// Värdet i databasen och i formuläret.
    pub fn as_str(self) -> &'static str {
        match self {
            Form::Aktiebolag => "aktiebolag",
            Form::Handelsbolag => "handelsbolag",
            Form::Kommanditbolag => "kommanditbolag",
            Form::EkonomiskForening => "ekonomisk_forening",
            Form::Bostadsrattsforening => "bostadsrattsforening",
            Form::IdeellForening => "ideell_forening",
            Form::Stiftelse => "stiftelse",
            Form::Samfallighetsforening => "samfallighetsforening",
            Form::AnnanJuridiskPerson => "annan_juridisk_person",
        }
    }

    pub fn parse(value: &str) -> Option<Form> {
        Form::ALL.into_iter().find(|form| form.as_str() == value)
    }

    /// Som den visas, till exempel "Ekonomisk förening".
    pub fn label(self) -> &'static str {
        match self {
            Form::Aktiebolag => "Aktiebolag",
            Form::Handelsbolag => "Handelsbolag",
            Form::Kommanditbolag => "Kommanditbolag",
            Form::EkonomiskForening => "Ekonomisk förening",
            Form::Bostadsrattsforening => "Bostadsrättsförening",
            Form::IdeellForening => "Ideell förening",
            Form::Stiftelse => "Stiftelse",
            Form::Samfallighetsforening => "Samfällighetsförening",
            Form::AnnanJuridiskPerson => "Annan juridisk person",
        }
    }

    /// Frågan om kalenderår, för de former som har den (krav E3–E5).
    pub fn question(self) -> Option<Question> {
        match self {
            Form::Handelsbolag | Form::Kommanditbolag => Some(PERSON),
            Form::Samfallighetsforening => Some(Question {
                text: "Är samfälligheten delägarbeskattad, så att delägarna tar upp sin del av \
                       intäkterna och kostnaderna i sina egna deklarationer?",
                hint: DELAGARE_HINT,
            }),
            Form::AnnanJuridiskPerson => Some(Question {
                text: "Förvaltar den juridiska personen en samfällighet där delägarna, inte den \
                       själv, beskattas för inkomsterna?",
                hint: DELAGARE_HINT,
            }),
            _ => None,
        }
    }
}

/// Den sparade företagsformen med svaret på frågan, om formen har den.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Foretagsform {
    pub form: Form,
    /// `None` för de former som inte har frågan. Ett svar sparas bara för de som har den (E5).
    pub svar: Option<bool>,
}

impl Foretagsform {
    /// Formen med svaret, där ett svar för en form utan frågan inte sparas.
    pub fn new(form: Form, svar: Option<bool>) -> Self {
        Self {
            form,
            svar: form.question().and(svar),
        }
    }

    /// Om räkenskapsåret måste vara kalenderår: när svaret på frågan är ja (krav E3 och E4).
    pub fn kalenderar(self) -> bool {
        self.svar == Some(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn forms() {
        let labels: Vec<&str> = Form::ALL.iter().map(|form| form.label()).collect();
        assert_eq!(
            labels,
            [
                "Aktiebolag",
                "Handelsbolag",
                "Kommanditbolag",
                "Ekonomisk förening",
                "Bostadsrättsförening",
                "Ideell förening",
                "Stiftelse",
                "Samfällighetsförening",
                "Annan juridisk person",
            ]
        );
        for form in Form::ALL {
            assert_eq!(Form::parse(form.as_str()), Some(form));
        }
        assert_eq!(Form::parse("enskild_firma"), None);
        assert_eq!(Form::parse(""), None);
    }

    #[test]
    fn question() {
        let with: Vec<Form> = Form::ALL
            .into_iter()
            .filter(|form| form.question().is_some())
            .collect();
        assert_eq!(
            with,
            [
                Form::Handelsbolag,
                Form::Kommanditbolag,
                Form::Samfallighetsforening,
                Form::AnnanJuridiskPerson
            ]
        );
        let e3 = "Ska en fysisk person beskattas för hela eller en del av bolagets inkomst?";
        assert_eq!(Form::Handelsbolag.question().unwrap().text, e3);
        assert_eq!(Form::Kommanditbolag.question().unwrap().text, e3);
        assert_eq!(
            Form::Handelsbolag.question().unwrap().hint,
            "Svarar du ja måste räkenskapsåret vara kalenderår."
        );
        assert_eq!(
            Form::Samfallighetsforening.question().unwrap().text,
            "Är samfälligheten delägarbeskattad, så att delägarna tar upp sin del av intäkterna \
             och kostnaderna i sina egna deklarationer?"
        );
        assert_eq!(
            Form::AnnanJuridiskPerson.question().unwrap().text,
            "Förvaltar den juridiska personen en samfällighet där delägarna, inte den själv, \
             beskattas för inkomsterna?"
        );
        assert_eq!(
            Form::AnnanJuridiskPerson.question().unwrap().hint,
            "Det gäller de flesta vägsamfälligheter, gemensamhetsanläggningar, viltvårdsområden \
             och fiskevårdsområden. Svarar du ja måste räkenskapsåret vara kalenderår."
        );
    }

    #[test]
    fn kalenderar() {
        assert!(Foretagsform::new(Form::Handelsbolag, Some(true)).kalenderar());
        assert!(!Foretagsform::new(Form::Handelsbolag, Some(false)).kalenderar());
        assert!(Foretagsform::new(Form::Samfallighetsforening, Some(true)).kalenderar());
        // Ett svar för en form utan frågan sparas inte (E5).
        let ab = Foretagsform::new(Form::Aktiebolag, Some(true));
        assert_eq!(ab.svar, None);
        assert!(!ab.kalenderar());
    }
}
