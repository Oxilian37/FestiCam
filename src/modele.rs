//! Données d'un modèle : suite ordonnée d'éléments, sauvegardée dans un fichier `.festicam`.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};

pub const EXTENSION: &str = "festicam";
const VERSION: u32 = 1;

pub const DUREE_MIN: f64 = 0.5;
pub const DUREE_MAX: f64 = 24.0 * 3600.0;
pub const DUREE_DEFAUT: f64 = 10.0;
pub const INTERVALLE_DEFAUT: f64 = 3.0;

/// Durée de base des transitions, tant que l'utilisateur ne l'a pas changée dans Paramètres.
pub const DUREE_TRANSITION_DEFAUT: f64 = 1.0;
pub const DUREE_TRANSITION_MIN: f64 = 0.1;
pub const DUREE_TRANSITION_MAX: f64 = 60.0;

pub fn borner_transition(secondes: f64) -> f64 {
    if secondes.is_finite() {
        secondes.clamp(DUREE_TRANSITION_MIN, DUREE_TRANSITION_MAX)
    } else {
        DUREE_TRANSITION_DEFAUT
    }
}

pub fn borner_duree(secondes: f64) -> f64 {
    if secondes.is_finite() { secondes.clamp(DUREE_MIN, DUREE_MAX) } else { DUREE_DEFAUT }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Transition {
    Coupe,
    #[default]
    Fondu,
    FonduNoir,
    Balayage,
}

impl Transition {
    pub const TOUTES: [Self; 4] = [Self::Coupe, Self::Fondu, Self::FonduNoir, Self::Balayage];

    pub fn nom(self) -> &'static str {
        match self {
            Self::Coupe => "Coupe",
            Self::Fondu => "Fondu",
            Self::FonduNoir => "Fondu au noir",
            Self::Balayage => "Balayage",
        }
    }
}

/// Ajustement d'un média dont la forme n'est pas celle du projecteur.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Cadrage {
    /// Montré en entier, avec des bandes noires.
    #[default]
    Entier,
    /// Remplit l'écran, les bords sont coupés.
    Rempli,
}

impl Cadrage {
    pub const TOUS: [Self; 2] = [Self::Entier, Self::Rempli];

    pub fn nom(self) -> &'static str {
        match self {
            Self::Entier => "En entier, avec bandes noires",
            Self::Rempli => "Remplir l’écran, bords coupés",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Ordre {
    Aleatoire,
    #[default]
    Nom,
    Date,
}

impl Ordre {
    pub const TOUS: [Self; 3] = [Self::Aleatoire, Self::Nom, Self::Date];

    pub fn nom(self) -> &'static str {
        match self {
            Self::Aleatoire => "Aléatoire",
            Self::Nom => "Nom",
            Self::Date => "Date",
        }
    }
}

/// Réglage propre à un fichier d'un dossier.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ReglageFichier {
    /// `None` : intervalle global du dossier.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub duree: Option<f64>,
    pub son: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Dossier {
    pub chemin: PathBuf,
    pub intervalle: f64,
    #[serde(default)]
    pub ordre: Ordre,
    /// Réglages par nom de fichier.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub fichiers: BTreeMap<String, ReglageFichier>,
}

impl Dossier {
    pub fn duree_fichier(&self, nom: &str) -> f64 {
        borner_duree(self.fichiers.get(nom).and_then(|r| r.duree).unwrap_or(self.intervalle))
    }

    pub fn son_fichier(&self, nom: &str) -> bool {
        self.fichiers.get(nom).is_some_and(|r| r.son)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "kebab-case")]
pub enum Source {
    Camera {
        identifiant: String,
        nom: String,
    },
    Image {
        chemin: PathBuf,
    },
    Video {
        chemin: PathBuf,
        /// Coupé par défaut.
        #[serde(default)]
        son: bool,
    },
    Dossier(Dossier),
}

impl Source {
    pub fn chemin(&self) -> Option<&Path> {
        match self {
            Self::Camera { .. } => None,
            Self::Image { chemin } | Self::Video { chemin, .. } => Some(chemin),
            Self::Dossier(dossier) => Some(&dossier.chemin),
        }
    }

    pub fn definir_chemin(&mut self, nouveau: PathBuf) {
        match self {
            Self::Camera { .. } => {}
            Self::Image { chemin } | Self::Video { chemin, .. } => *chemin = nouveau,
            Self::Dossier(dossier) => dossier.chemin = nouveau,
        }
    }

    /// Vrai si le fichier ou le dossier n'est plus à l'endroit mémorisé.
    pub fn introuvable(&self) -> bool {
        match self {
            Self::Camera { .. } => false,
            Self::Image { chemin } | Self::Video { chemin, .. } => !chemin.is_file(),
            Self::Dossier(dossier) => !dossier.chemin.is_dir(),
        }
    }

    pub fn nom(&self) -> String {
        match self {
            Self::Camera { nom, .. } => nom.clone(),
            _ => self.chemin().map(nom_fichier).unwrap_or_default(),
        }
    }
}

pub fn nom_fichier(chemin: &Path) -> String {
    chemin.file_name().unwrap_or(chemin.as_os_str()).to_string_lossy().into_owned()
}

/// Un élément de la timeline. Un dossier compte pour un seul élément.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Element {
    /// Repère interne, propre à l'exécution en cours et jamais sauvegardé.
    #[serde(skip, default = "nouvel_identifiant")]
    pub id: u64,
    #[serde(flatten)]
    pub source: Source,
    pub duree: f64,
    /// Transition vers l'élément suivant ; pour le dernier, vers le premier.
    #[serde(default)]
    pub transition: Transition,
    /// `None` : durée de base réglée dans Paramètres.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duree_transition: Option<f64>,
    #[serde(default)]
    pub cadrage: Cadrage,
}

impl PartialEq for Element {
    fn eq(&self, autre: &Self) -> bool {
        self.source == autre.source
            && self.duree == autre.duree
            && self.transition == autre.transition
            && self.duree_transition == autre.duree_transition
            && self.cadrage == autre.cadrage
    }
}

pub fn nouvel_identifiant() -> u64 {
    static SUIVANT: AtomicU64 = AtomicU64::new(1);
    SUIVANT.fetch_add(1, Ordering::Relaxed)
}

impl Element {
    pub fn nouveau(source: Source, transition: Transition) -> Self {
        Self {
            id: nouvel_identifiant(),
            source,
            duree: DUREE_DEFAUT,
            transition,
            duree_transition: None,
            cadrage: Cadrage::default(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Modele {
    version: u32,
    pub nom: String,
    pub elements: Vec<Element>,
}

impl Default for Modele {
    fn default() -> Self {
        Self { version: VERSION, nom: "Sans titre".into(), elements: Vec::new() }
    }
}

impl Modele {
    pub fn duree_totale(&self) -> f64 {
        self.elements.iter().map(|e| e.duree).sum()
    }

    pub fn ouvrir(chemin: &Path) -> Result<Self> {
        let texte = std::fs::read_to_string(chemin).context("lecture du fichier impossible")?;
        Self::depuis_texte(&texte)
    }

    fn depuis_texte(texte: &str) -> Result<Self> {
        let valeur: serde_json::Value =
            serde_json::from_str(texte).context("ce fichier n’est pas un modèle FestiCam")?;
        match valeur.get("version").and_then(serde_json::Value::as_u64) {
            None => bail!("ce fichier n’est pas un modèle FestiCam"),
            Some(version) if version > VERSION.into() => {
                bail!("ce modèle vient d’une version plus récente de FestiCam")
            }
            Some(_) => {}
        }
        let mut modele: Self = serde_json::from_value(valeur).context("modèle abîmé")?;
        for element in &mut modele.elements {
            element.duree = borner_duree(element.duree);
            element.duree_transition = element.duree_transition.map(borner_transition);
            if let Source::Dossier(dossier) = &mut element.source {
                dossier.intervalle = borner_duree(dossier.intervalle);
                for reglage in dossier.fichiers.values_mut() {
                    reglage.duree = reglage.duree.map(borner_duree);
                }
            }
        }
        Ok(modele)
    }

    pub fn sauvegarder(&self, chemin: &Path) -> Result<()> {
        ecrire_json(chemin, self)
    }
}

/// Écrit d'abord à côté puis remplace : une coupure ne laisse jamais un fichier à moitié écrit.
pub fn ecrire_json(chemin: &Path, valeur: &impl Serialize) -> Result<()> {
    let mut nom = chemin.file_name().context("nom de fichier manquant")?.to_os_string();
    nom.push(".tmp");
    let provisoire = chemin.with_file_name(nom);
    let mut fichier = std::fs::File::create(&provisoire).context("écriture impossible")?;
    fichier.write_all(serde_json::to_string_pretty(valeur)?.as_bytes())?;
    fichier.sync_all()?;
    drop(fichier);
    std::fs::rename(&provisoire, chemin).context("écriture impossible")?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn exemple() -> Modele {
        let mut fichiers = BTreeMap::new();
        fichiers.insert("logo.png".to_string(), ReglageFichier { duree: Some(5.0), son: false });
        fichiers.insert("clip.mp4".to_string(), ReglageFichier { duree: None, son: true });
        let dossier = Dossier {
            chemin: "/medias/soirée".into(),
            intervalle: 3.0,
            ordre: Ordre::Date,
            fichiers,
        };
        let mut elements = vec![
            Element::nouveau(
                Source::Camera { identifiant: "usb:046d:0825:A1".into(), nom: "Cam 1".into() },
                Transition::Fondu,
            ),
            Element::nouveau(Source::Dossier(dossier), Transition::FonduNoir),
            Element::nouveau(
                Source::Video { chemin: "/medias/ouverture.mp4".into(), son: true },
                Transition::Balayage,
            ),
            Element::nouveau(
                Source::Image { chemin: "/medias/affiche.jpg".into() },
                Transition::Coupe,
            ),
        ];
        elements[2].cadrage = Cadrage::Rempli;
        elements[3].duree = 4.5;
        elements[1].duree_transition = Some(2.5);
        Modele { nom: "Soirée".into(), elements, ..Default::default() }
    }

    #[test]
    fn sauvegarde_puis_reouverture_conserve_tout() {
        let dossier = tempfile::tempdir().unwrap();
        let chemin = dossier.path().join("soirée.festicam");
        let modele = exemple();
        modele.sauvegarder(&chemin).unwrap();
        // Une seconde sauvegarde remplace la première.
        modele.sauvegarder(&chemin).unwrap();
        assert_eq!(Modele::ouvrir(&chemin).unwrap(), modele);
        assert_eq!(std::fs::read_dir(dossier.path()).unwrap().count(), 1);
    }

    #[test]
    fn son_coupe_et_image_entiere_par_defaut() {
        let modele = Modele::depuis_texte(
            r#"{"version":1,"nom":"m","elements":[
                {"type":"video","chemin":"/a.mp4","duree":8},
                {"type":"dossier","chemin":"/d","intervalle":3,"duree":10,"fichiers":{"a.mp4":{}}}
            ]}"#,
        )
        .unwrap();
        assert!(matches!(modele.elements[0].source, Source::Video { son: false, .. }));
        assert_eq!(modele.elements[0].cadrage, Cadrage::Entier);
        assert_eq!(modele.elements[0].duree_transition, None);
        let Source::Dossier(dossier) = &modele.elements[1].source else { panic!() };
        assert!(!dossier.son_fichier("a.mp4"));
        assert!(!dossier.son_fichier("absent.mp4"));
    }

    #[test]
    fn reglage_individuel_avant_intervalle_global() {
        let modele = exemple();
        let Source::Dossier(dossier) = &modele.elements[1].source else { panic!() };
        assert_eq!(dossier.duree_fichier("logo.png"), 5.0);
        assert_eq!(dossier.duree_fichier("clip.mp4"), 3.0);
        assert_eq!(dossier.duree_fichier("autre.png"), 3.0);
        assert!(dossier.son_fichier("clip.mp4"));
    }

    #[test]
    fn fichiers_illisibles_refuses_avec_une_explication() {
        for (texte, attendu) in [
            ("pas du json", "n’est pas un modèle"),
            ("{}", "n’est pas un modèle"),
            (r#"{"version":99,"nom":"x","elements":[]}"#, "plus récente"),
            (r#"{"version":1,"nom":"x"}"#, "abîmé"),
        ] {
            let erreur = Modele::depuis_texte(texte).unwrap_err().to_string();
            assert!(erreur.contains(attendu), "{texte} → {erreur}");
        }
    }

    #[test]
    fn durees_absurdes_ramenees_dans_les_bornes() {
        let modele = Modele::depuis_texte(
            r#"{"version":1,"nom":"m","elements":[
                {"type":"image","chemin":"/a.png","duree":0},
                {"type":"dossier","chemin":"/d","intervalle":-3,"duree":1e12}
            ]}"#,
        )
        .unwrap();
        assert_eq!(modele.elements[0].duree, DUREE_MIN);
        assert_eq!(modele.elements[1].duree, DUREE_MAX);
        let Source::Dossier(dossier) = &modele.elements[1].source else { panic!() };
        assert_eq!(dossier.intervalle, DUREE_MIN);
    }

    #[test]
    fn modification_detectee_sans_tenir_compte_du_repere_interne() {
        let (a, mut b) = (exemple(), exemple());
        assert_ne!(a.elements[0].id, b.elements[0].id);
        assert_eq!(a, b);
        b.elements[0].duree = 11.0;
        assert_ne!(a, b);
    }
}
