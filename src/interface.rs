//! Éditeur : état, règles de l'interface et disposition générale. Le dessin de chaque zone est
//! dans les sous-modules.

mod apercu;
mod manuel;
mod modales;
mod sources;
mod style;
mod timeline;

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use egui::{Align, Key, KeyboardShortcut, Layout, Modifiers, Panel, Ui};

use crate::bibliotheque::{self, Import, Vignettes};
use crate::cameras::{self, Choix};
use crate::ecrans::Ecran;
use crate::lecture::Evenement;
use crate::modele::{EXTENSION, Element, Modele, Source, borner_duree, nouvel_identifiant};
use crate::moteur::{Commande, EtatCanal, Publication};
use crate::preferences::{self, Preferences};
use manuel::Manuel;
use modales::Modale;
use style::Groupe;

/// Ce que l'éditeur demande à l'application, qui détient les fenêtres et le moteur.
pub enum Action {
    Moteur(Commande),
    Diffuser { ecran: Ecran, programme: u64, elements: Vec<Element> },
    Arreter,
    PlacerEditeur(Ecran),
    Quitter,
}

/// Une texture du moteur, enregistrée pour l'éditeur.
#[derive(Clone, Copy)]
pub struct Image {
    pub texture: egui::TextureId,
    pub taille: egui::Vec2,
}

#[derive(Default)]
pub struct Images {
    pub apercu: Option<Image>,
    pub antenne: Option<Image>,
    pub cameras: HashMap<String, Image>,
}

/// Un modèle ouvert.
#[derive(Clone)]
struct Document {
    id: u64,
    modele: Modele,
    chemin: Option<PathBuf>,
    /// Contenu du fichier, pour savoir s'il reste des changements à enregistrer.
    enregistre: Vec<Element>,
    duree_dossier_enregistree: f64,
}

impl Document {
    fn nouveau(modele: Modele, chemin: Option<PathBuf>) -> Self {
        let enregistre = modele.elements.clone();
        let duree_dossier_enregistree = modele.duree_dossier;
        Self { id: nouvel_identifiant(), modele, chemin, enregistre, duree_dossier_enregistree }
    }

    fn modifie(&self) -> bool {
        self.modele.elements != self.enregistre
            || self.modele.duree_dossier != self.duree_dossier_enregistree
    }
}

/// Instantané de la timeline, pour Ctrl+Z et Ctrl+Y.
#[derive(Clone)]
pub(super) struct Instantane {
    elements: Vec<Element>,
    duree_dossier: f64,
    selection: Option<u64>,
}

/// La diffusion en cours. Son modèle est distinct de celui ouvert dans l'éditeur.
struct Antenne {
    document: Document,
    ecran: Ecran,
    /// Modèle qui va prendre la suite, et s'il doit passer tout de suite.
    suivant: Option<(Document, bool)>,
    /// Projecteur débranché : écrans qui restaient à ce moment-là.
    attente: Option<Vec<Ecran>>,
    /// Présent en mode manuel.
    manuel: Option<Manuel>,
}

struct Message {
    texte: String,
    /// Élément concerné : le message s'efface quand il redevient disponible.
    element: Option<u64>,
}

/// Ce que l'utilisateur voulait faire quand on lui a proposé d'enregistrer.
#[derive(Clone, Debug, PartialEq)]
enum Suite {
    Nouveau,
    Ouvrir,
    ModeleDiffuse,
    Quitter,
}

enum Demande {
    Importer,
    Retrouver { element: u64 },
    DestinationPhotomaton,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Suppression {
    Timeline(u64),
    Fichier(Option<PathBuf>),
    Camera(String),
}

#[derive(Clone, Debug, PartialEq)]
enum But {
    Diffuser(Ecran),
    Passer { immediat: bool },
}

/// Contrôle des caméras d'un modèle avant de le montrer au projecteur.
#[derive(Clone)]
struct Verification {
    but: But,
    debut: Instant,
    /// Faux : seules les caméras du modèle et la préférée sont essayées. Vrai : toutes.
    etendue: bool,
    /// Caméra à utiliser à la place de chaque caméra mémorisée.
    choix: HashMap<String, String>,
}

const ATTENTE_CAMERAS: Duration = Duration::from_secs(10);
/// Texte exact du bandeau quand un téléphone branché a besoin de FestiCam Caméra plus récent.
pub(crate) const MESSAGE_MAJ_TELEPHONE: &str = "Faut le faire !!!";

pub struct Interface {
    document: Document,
    antenne: Option<Antenne>,
    pub preferences: Preferences,
    preferences_enregistrees: Preferences,
    vignettes: Vignettes,
    groupe: Groupe,
    recherche: String,
    selection: Option<u64>,
    modale: Option<Modale>,
    messages: Vec<Message>,
    /// Pixels par seconde ; `None` : tout le modèle tient dans la fenêtre.
    zoom: Option<f32>,
    etirement: Option<timeline::Etirement>,
    demande: Option<(Demande, Receiver<Vec<PathBuf>>)>,
    imports: Vec<Receiver<Import>>,
    pub ecrans: Vec<Ecran>,
    pub ecran_editeur: Option<Ecran>,
    publication: Publication,
    actions: Vec<Action>,
    dernier_apercu: Vec<Element>,
    dernieres_connues: BTreeSet<String>,
    dernieres_voulues: BTreeSet<String>,
    derniere_duree: Option<f64>,
    /// Téléphones dont les réglages retenus ont déjà été redemandés depuis leur retour.
    telephones_repris: BTreeSet<String>,
    historique: Vec<Instantane>,
    a_retablir: Vec<Instantane>,
    photomatons: HashMap<String, (crate::photomaton::Surveillance, crate::photomaton::Etat)>,
    photomaton_envoi: std::sync::mpsc::Sender<crate::photomaton::Evenement>,
    photomaton_reception: Receiver<crate::photomaton::Evenement>,
    telephones_presents: std::sync::Arc<std::sync::Mutex<Vec<String>>>,
    /// Téléphones déjà prévenus pour une mise à jour de FestiCam Caméra, jusqu’au débranchement.
    telephones_maj_proposes: BTreeSet<String>,
    mise_a_jour: crate::mise_a_jour::Etat,
    mise_a_jour_reception: Option<Receiver<crate::mise_a_jour::Etat>>,
    /// Installateur à lancer juste avant de quitter, après « Redémarrer pour installer ».
    installateur_mise_a_jour: Option<PathBuf>,
    /// Au démarrage seulement : télécharger, installer et relancer sans clic.
    mise_a_jour_auto: bool,
    dernier_tirage_photos: Option<Instant>,
    photomatons_repris: bool,
    tirage_photos: Option<Receiver<()>>,
}

impl Interface {
    pub fn nouvelle(ctx: &egui::Context, preferences: Preferences, mise_a_jour_auto: bool) -> Self {
        style::installer(ctx);
        let (photomaton_envoi, photomaton_reception) = crate::photomaton::canal();
        let telephones_presents = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        Self {
            document: Document::nouveau(Modele::default(), None),
            antenne: None,
            preferences_enregistrees: preferences.clone(),
            preferences,
            vignettes: Vignettes::default(),
            groupe: Groupe::Images,
            recherche: String::new(),
            selection: None,
            modale: None,
            messages: Vec::new(),
            zoom: None,
            etirement: None,
            demande: None,
            imports: Vec::new(),
            ecrans: Vec::new(),
            ecran_editeur: None,
            publication: Publication::default(),
            actions: Vec::new(),
            dernier_apercu: Vec::new(),
            dernieres_connues: BTreeSet::new(),
            dernieres_voulues: BTreeSet::new(),
            derniere_duree: None,
            telephones_repris: BTreeSet::new(),
            historique: Vec::new(),
            a_retablir: Vec::new(),
            photomatons: HashMap::new(),
            photomaton_envoi,
            photomaton_reception,
            telephones_presents,
            telephones_maj_proposes: BTreeSet::new(),
            mise_a_jour: crate::mise_a_jour::Etat::Indisponible,
            mise_a_jour_reception: Some(crate::mise_a_jour::verifier()),
            installateur_mise_a_jour: None,
            mise_a_jour_auto: mise_a_jour_auto && crate::mise_a_jour::installation_officielle(),
            dernier_tirage_photos: None,
            photomatons_repris: false,
            tirage_photos: None,
        }
    }

    pub fn titre(&self) -> String {
        let marque = if self.document.modifie() { " (modifié)" } else { "" };
        format!("{}{marque} — FestiCam", self.document.modele.nom)
    }

    /// Le modèle ouvert est celui du projecteur : il ne se modifie pas.
    fn verrouille(&self) -> bool {
        self.antenne.as_ref().is_some_and(|a| a.document.id == self.document.id)
    }

    /// Lecture montrée par l'éditeur : celle du projecteur, ou l'aperçu d'un autre modèle.
    fn canal(&self) -> Option<&EtatCanal> {
        if self.verrouille() {
            self.publication.antenne.as_ref()
        } else {
            self.publication.apercu.as_ref()
        }
    }

    /// Média montré au projecteur, et nombre d'images présentées depuis le début.
    pub fn au_projecteur(&self) -> (Option<String>, u64) {
        let nom = self.publication.antenne.as_ref().and_then(|canal| canal.a_l_ecran.clone());
        (nom, self.publication.images_projetees)
    }

    pub fn derniere_publication(&self) -> Publication {
        self.publication.clone()
    }

    pub fn prevenir(&mut self, texte: &str) {
        self.message(texte, None);
    }

    fn envoyer(&mut self, commande: Commande) {
        self.actions.push(Action::Moteur(commande));
    }

    fn message(&mut self, texte: impl Into<String>, element: Option<u64>) {
        let texte = texte.into();
        if self.messages.iter().any(|m| m.texte == texte) {
            return;
        }
        log::info!("{texte}");
        self.messages.push(Message { texte, element });
        if self.messages.len() > 4 {
            self.messages.remove(0);
        }
    }

    // --- Modèles -------------------------------------------------------------------------------

    /// Exécute `suite`, après avoir proposé d'enregistrer les changements.
    fn demander(&mut self, suite: Suite) {
        if self.document.modifie() {
            self.modale = Some(Modale::NonEnregistre(suite));
        } else {
            self.continuer(suite);
        }
    }

    fn continuer(&mut self, suite: Suite) {
        match suite {
            Suite::Nouveau => self.montrer(Document::nouveau(Modele::default(), None)),
            Suite::Ouvrir => self.ouvrir_liste(),
            Suite::ModeleDiffuse => {
                if let Some(antenne) = &self.antenne {
                    self.montrer(antenne.document.clone());
                }
            }
            Suite::Quitter => {
                if let Some(chemin) = self.installateur_mise_a_jour.take()
                    && let Err(erreur) = crate::mise_a_jour::lancer_installateur(&chemin)
                {
                    self.message(&erreur, None);
                    return;
                }
                self.actions.push(Action::Quitter);
            }
        }
    }

    fn montrer(&mut self, document: Document) {
        self.document = document;
        self.selection = None;
        self.zoom = None;
        self.modale = None;
        self.historique.clear();
        self.a_retablir.clear();
        // Ceux de la diffusion en cours restent, les autres parlaient du modèle qu'on quitte.
        let diffusion = self.antenne.is_some();
        self.messages
            .retain(|m| diffusion && m.element.is_none() && !m.texte.contains("ne s’ouvre pas"));
        self.envoyer(Commande::Pause);
        self.envoyer(Commande::AllerA(0, 0.0));
    }

    pub fn ouvrir(&mut self, chemin: &Path) {
        // Le modèle diffusé est repris tel qu'il est au projecteur.
        if let Some(antenne) = &self.antenne
            && antenne.document.chemin.as_deref() == Some(chemin)
        {
            self.montrer(antenne.document.clone());
            return;
        }
        match Modele::ouvrir(chemin) {
            Ok(mut modele) => {
                modele.nom = nom_modele(chemin);
                for element in &modele.elements {
                    if let Source::Camera { identifiant, nom } = &element.source {
                        self.preferences
                            .cameras
                            .entry(identifiant.clone())
                            .or_insert_with(|| nom.clone());
                    }
                }
                self.montrer(Document::nouveau(modele, Some(chemin.to_path_buf())));
                self.chercher_medias_perdus();
            }
            Err(erreur) => {
                let nom = crate::modele::nom_fichier(chemin);
                self.message(format!("« {nom} » ne s’ouvre pas : {erreur}."), None);
            }
        }
    }

    fn enregistrer(&mut self, suite: Option<Suite>) {
        let deja_range = self.document.chemin.as_ref().is_some_and(|chemin| {
            preferences::dossier_modeles()
                .is_some_and(|dossier| chemin.parent() == Some(dossier.as_path()))
        });
        if let Some(chemin) = self.document.chemin.clone().filter(|_| deja_range) {
            self.enregistrer_dans(chemin, suite);
        } else {
            let nom = if self.document.modele.nom == "Sans titre" {
                String::new()
            } else {
                self.document.modele.nom.clone()
            };
            self.modale = Some(Modale::NomModele { nom, suite, refus: None });
        }
    }

    /// Range le modèle sous ce nom, dans le dossier de FestiCam.
    fn ranger(&mut self, nom: &str, suite: Option<Suite>) -> Result<(), String> {
        let Some(fichier) = nom_fichier_modele(nom) else {
            return Err("Donnez un nom, sans barre ni caractère interdit.".into());
        };
        let Some(dossier) = preferences::dossier_modeles() else {
            return Err("Le dossier des modèles est introuvable.".into());
        };
        let chemin = dossier.join(fichier);
        if chemin.exists() && self.document.chemin.as_ref() != Some(&chemin) {
            return Err("Un modèle porte déjà ce nom.".into());
        }
        if let Err(erreur) = std::fs::create_dir_all(&dossier) {
            return Err(format!("Le dossier des modèles n’est pas créé : {erreur}."));
        }
        self.enregistrer_dans(chemin, suite);
        Ok(())
    }

    fn ouvrir_liste(&mut self) {
        self.modale = Some(Modale::OuvrirModele { modeles: modeles_ranges(), choisi: None });
    }

    fn enregistrer_dans(&mut self, chemin: PathBuf, suite: Option<Suite>) {
        for element in &mut self.document.modele.elements {
            if let Source::Camera { identifiant, nom } = &mut element.source
                && let Some(choisi) = self.preferences.nom_camera(identifiant)
            {
                *nom = choisi.to_string();
            }
        }
        self.document.modele.nom = nom_modele(&chemin);
        if let Err(erreur) = self.document.modele.sauvegarder(&chemin) {
            self.message(format!("Le modèle n’est pas enregistré : {erreur:#}."), None);
            return;
        }
        self.document.enregistre = self.document.modele.elements.clone();
        self.document.duree_dossier_enregistree = self.document.modele.duree_dossier;
        self.document.chemin = Some(chemin);
        if let Some(antenne) = &mut self.antenne
            && antenne.document.id == self.document.id
        {
            antenne.document = self.document.clone();
        }
        if let Some(suite) = suite {
            self.modale = None;
            self.continuer(suite);
        }
    }

    /// Ouvre la fenêtre de fichiers du système, sans bloquer l'éditeur.
    fn choisir_fichiers(&mut self, demande: Demande) {
        if self.demande.is_some() {
            return;
        }
        let ouvrir: Box<dyn FnOnce() -> Vec<PathBuf> + Send> = match &demande {
            Demande::Importer => return,
            Demande::DestinationPhotomaton => Box::new(|| {
                rfd::FileDialog::new()
                    .set_title("Dossier sur l’ordinateur")
                    .pick_folder()
                    .into_iter()
                    .collect()
            }),
            Demande::Retrouver { element } => {
                let Some(element) = self.element(*element) else { return };
                let titre = format!("Retrouver « {} »", element.source.nom());
                let dossier = matches!(element.source, Source::Dossier(_));
                Box::new(move || {
                    let fenetre = rfd::FileDialog::new().set_title(titre);
                    if dossier { fenetre.pick_folder() } else { fenetre.pick_file() }
                        .into_iter()
                        .collect()
                })
            }
        };
        self.lancer_demande(demande, ouvrir);
    }

    fn importer(&mut self) {
        let groupe = self.groupe;
        self.lancer_demande(
            Demande::Importer,
            Box::new(move || match groupe {
                Groupe::Dossiers => rfd::FileDialog::new()
                    .set_title("Importer des dossiers")
                    .pick_folders()
                    .unwrap_or_default(),
                Groupe::Videos => rfd::FileDialog::new()
                    .set_title("Importer des vidéos")
                    .add_filter("Vidéos", crate::dossier::EXTENSIONS_VIDEO)
                    .pick_files()
                    .unwrap_or_default(),
                _ => rfd::FileDialog::new()
                    .set_title("Importer des images")
                    .add_filter("Images", crate::dossier::EXTENSIONS_IMAGE)
                    .pick_files()
                    .unwrap_or_default(),
            }),
        );
    }

    fn lancer_demande(
        &mut self,
        demande: Demande,
        ouvrir: Box<dyn FnOnce() -> Vec<PathBuf> + Send>,
    ) {
        if self.demande.is_some() {
            return;
        }
        let (envoi, reception) = channel();
        // macOS n'accepte ses fenêtres que dans le fil principal.
        if cfg!(target_os = "macos") {
            let _ = envoi.send(ouvrir());
        } else {
            std::thread::spawn(move || envoi.send(ouvrir()));
        }
        self.demande = Some((demande, reception));
    }

    fn recevoir_fichiers(&mut self) {
        use std::sync::mpsc::TryRecvError;
        let Some((_, reception)) = &self.demande else { return };
        let chemins = match reception.try_recv() {
            Ok(chemins) => chemins,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Vec::new(),
        };
        let Some((demande, _)) = self.demande.take() else { return };
        let Some(premier) = chemins.first().cloned() else { return };
        match demande {
            Demande::Importer => self.ajouter_sources(chemins),
            Demande::Retrouver { element } => self.retrouver(element, &premier),
            Demande::DestinationPhotomaton => {
                if let Some(Modale::AjoutPhotomaton { destination, .. }) = &mut self.modale {
                    *destination = premier;
                }
            }
        }
    }

    /// Remplace le chemin d'un média déplacé, et celui des autres médias manquants qui se trouvent
    /// au même nouvel endroit.
    fn retrouver(&mut self, id: u64, nouveau: &Path) {
        let voisin = nouveau.parent().map(Path::to_path_buf);
        for element in &mut self.document.modele.elements {
            if element.id == id {
                element.source.definir_chemin(nouveau.to_path_buf());
            } else if element.source.introuvable()
                && let (Some(dossier), Some(chemin)) = (&voisin, element.source.chemin())
                && let Some(nom) = chemin.file_name()
                && dossier.join(nom).exists()
            {
                element.source.definir_chemin(dossier.join(nom));
            }
        }
        self.chercher_medias_perdus();
    }

    fn chercher_medias_perdus(&mut self) {
        let elements = self.document.modele.elements.iter();
        let perdus: Vec<u64> = elements.filter(|e| e.source.introuvable()).map(|e| e.id).collect();
        self.modale = (!perdus.is_empty()).then_some(Modale::MediasPerdus(perdus));
    }

    pub fn ajouter_sources(&mut self, chemins: Vec<PathBuf>) {
        let (envoi, reception) = channel();
        std::thread::spawn(move || envoi.send(bibliotheque::explorer(chemins)));
        self.imports.push(reception);
    }

    fn recevoir_imports(&mut self) {
        let recus: Vec<Import> = self.imports.iter().filter_map(|r| r.try_recv().ok()).collect();
        if recus.is_empty() {
            return;
        }
        self.imports.clear();
        for import in recus {
            if let Some(premier) = import.chemins.first() {
                self.groupe = match bibliotheque::source(premier) {
                    Source::Image { .. } => Groupe::Images,
                    Source::Video { .. } => Groupe::Videos,
                    _ => Groupe::Dossiers,
                };
            }
            for chemin in import.chemins {
                self.vignettes.oublier(&chemin);
                if !self.preferences.sources.contains(&chemin) {
                    self.preferences.sources.push(chemin);
                }
            }
            if import.refuses > 0 {
                self.message(
                    format!(
                        "{} fichier(s) ignoré(s) : ni image, ni vidéo reconnue.",
                        import.refuses
                    ),
                    None,
                );
            }
            if import.tronque {
                let limite = bibliotheque::SOUS_DOSSIERS_MAX;
                self.message(
                    format!("Trop de sous-dossiers : seuls les {limite} premiers sont importés."),
                    None,
                );
            }
        }
    }

    // --- Éléments ------------------------------------------------------------------------------

    fn element(&self, id: u64) -> Option<&Element> {
        self.document.modele.elements.iter().find(|e| e.id == id)
    }

    pub(super) fn element_mut(&mut self, id: u64) -> Option<&mut Element> {
        self.document.modele.elements.iter_mut().find(|e| e.id == id)
    }

    pub(super) fn instantane(&self) -> Instantane {
        Instantane {
            elements: self.document.modele.elements.clone(),
            duree_dossier: self.document.modele.duree_dossier,
            selection: self.selection,
        }
    }

    pub(super) fn memoriser(&mut self) {
        if self.verrouille() {
            return;
        }
        self.historique.push(self.instantane());
        if self.historique.len() > 80 {
            self.historique.remove(0);
        }
        self.a_retablir.clear();
    }

    pub(super) fn memoriser_instantane(&mut self, instantane: Instantane) {
        if self.verrouille() {
            return;
        }
        self.historique.push(instantane);
        if self.historique.len() > 80 {
            self.historique.remove(0);
        }
        self.a_retablir.clear();
    }

    fn restaurer(&mut self, instantane: Instantane) {
        self.document.modele.elements = instantane.elements;
        self.document.modele.duree_dossier = instantane.duree_dossier;
        self.selection = instantane.selection;
        self.modale = None;
    }

    fn annuler(&mut self) {
        if self.verrouille() {
            return;
        }
        let Some(precedent) = self.historique.pop() else { return };
        self.a_retablir.push(self.instantane());
        self.restaurer(precedent);
    }

    fn retablir(&mut self) {
        if self.verrouille() {
            return;
        }
        let Some(suivant) = self.a_retablir.pop() else { return };
        self.historique.push(self.instantane());
        self.restaurer(suivant);
    }

    fn inserer(&mut self, source: Source, rang: usize) {
        if self.verrouille() {
            return;
        }
        self.memoriser();
        let mut element = Element::nouveau(source, self.preferences.transition);
        if let Source::Video { chemin, .. } = &element.source
            && let Some(duree) = self.vignettes.duree_video(chemin)
        {
            element.duree = borner_duree(duree);
        }
        if matches!(element.source, Source::Dossier(_)) {
            element.duree_propre = false;
            element.duree = self.document.modele.duree_dossier;
        }
        self.selection = Some(element.id);
        let elements = &mut self.document.modele.elements;
        elements.insert(rang.min(elements.len()), element);
    }

    fn deplacer(&mut self, id: u64, rang: usize) {
        if self.verrouille() {
            return;
        }
        self.memoriser();
        let elements = &mut self.document.modele.elements;
        let Some(ancien) = elements.iter().position(|e| e.id == id) else { return };
        let element = elements.remove(ancien);
        let rang = if rang > ancien { rang - 1 } else { rang };
        elements.insert(rang.min(elements.len()), element);
    }

    pub(super) fn demander_suppression_timeline(&mut self, id: u64) {
        if self.verrouille() {
            return;
        }
        let Some(element) = self.element(id) else { return };
        self.modale = Some(Modale::ConfirmerSuppression {
            texte: format!("Supprimer « {} » de la timeline ?", self.nom_element(element)),
            cible: Suppression::Timeline(id),
        });
    }

    pub(super) fn demander_suppression_bibliotheque(&mut self, source: &Source) {
        let nom = self.nom_source(source);
        let cible = match source {
            Source::Camera { identifiant, .. } => Suppression::Camera(identifiant.clone()),
            source => Suppression::Fichier(source.chemin().map(Path::to_path_buf)),
        };
        self.modale = Some(Modale::ConfirmerSuppression {
            texte: format!("Retirer « {nom} » de la bibliothèque ?"),
            cible,
        });
    }

    pub(super) fn supprimer(&mut self, id: u64) {
        if self.verrouille() {
            return;
        }
        self.memoriser();
        self.document.modele.elements.retain(|e| e.id != id);
        self.selection = None;
    }

    pub(super) fn retirer_bibliotheque(&mut self, cible: Suppression) {
        match cible {
            Suppression::Timeline(_) => {}
            Suppression::Fichier(chemin) => {
                self.preferences.sources.retain(|s| Some(s) != chemin.as_ref());
                if let Some(chemin) = &chemin
                    && let Some(id) = self.photomaton_de(chemin).map(|fiche| fiche.id.clone())
                {
                    self.retirer_photomaton(&id);
                }
            }
            Suppression::Camera(id) => {
                if let Some(ajoutees) = &mut self.preferences.cameras_ajoutees {
                    ajoutees.retain(|ajoutee| ajoutee != &id);
                }
            }
        }
    }

    fn nom_element(&self, element: &Element) -> String {
        self.nom_source(&element.source)
    }

    fn nom_source(&self, source: &Source) -> String {
        match source {
            Source::Camera { identifiant, nom } => {
                self.preferences.nom_camera(identifiant).unwrap_or(nom).to_string()
            }
            source => source.nom(),
        }
    }

    fn presentes(&self) -> Vec<String> {
        self.publication.cameras.iter().map(|c| c.id.clone()).collect()
    }

    /// Éléments tels que le moteur doit les lire, chaque caméra absente étant remplacée.
    fn resoudre(&self, document: &Document, choix: &HashMap<String, String>) -> Vec<Element> {
        let presentes = self.presentes();
        let mut elements = document.modele.elements.clone();
        for element in &mut elements {
            let Source::Camera { identifiant, nom } = &mut element.source else { continue };
            let preferee = self.preferences.camera_preferee.as_deref();
            let retenue = match choix.get(identifiant) {
                Some(choisie) => Some(choisie.clone()),
                None => match cameras::choisir(identifiant, preferee, &presentes) {
                    Choix::Prendre(id) => Some(id),
                    Choix::Demander(_) | Choix::Aucune => None,
                },
            };
            if let Some(retenue) = retenue {
                *identifiant = retenue;
            }
            if let Some(affiche) = self.preferences.nom_camera(identifiant) {
                *nom = affiche.to_string();
            }
        }
        elements
    }

    // --- Diffusion -----------------------------------------------------------------------------

    pub fn en_diffusion(&self) -> bool {
        self.antenne.is_some()
    }

    /// Écran de la diffusion, et écrans restants si le projecteur est débranché.
    pub fn projecteur(&self) -> Option<(&Ecran, Option<&[Ecran]>)> {
        self.antenne.as_ref().map(|a| (&a.ecran, a.attente.as_deref()))
    }

    pub fn projecteur_perdu(&mut self) {
        let restants = self.ecrans.clone();
        if let Some(antenne) = &mut self.antenne {
            antenne.attente = Some(restants);
            self.message(
                "Projecteur débranché. La diffusion reprendra dès qu’il sera rebranché.",
                None,
            );
        }
    }

    pub fn projecteur_revenu(&mut self, ecran: Ecran) {
        if let Some(antenne) = &mut self.antenne {
            antenne.ecran = ecran;
            antenne.attente = None;
            self.messages.retain(|m| !m.texte.starts_with("Projecteur débranché"));
            self.message("Projecteur rebranché : la diffusion a repris.", None);
        }
    }

    pub fn arreter(&mut self) {
        if self.antenne.take().is_some() {
            self.messages.retain(|m| !m.texte.starts_with("Projecteur "));
            self.actions.push(Action::Arreter);
        }
    }

    /// Lance la diffusion sans passer par le choix de l'écran, pour le contrôle automatique.
    pub fn diffuser_sur(&mut self, ecran: Ecran) {
        self.verifier(But::Diffuser(ecran));
    }

    fn verifier(&mut self, but: But) {
        self.modale = Some(Modale::Verification(Verification {
            but,
            debut: Instant::now(),
            etendue: false,
            choix: HashMap::new(),
        }));
    }

    fn cameras_du_modele(&self) -> BTreeSet<String> {
        let elements = self.document.modele.elements.iter();
        elements
            .filter_map(|e| match &e.source {
                Source::Camera { identifiant, .. } => Some(identifiant.clone()),
                _ => None,
            })
            .collect()
    }

    /// Caméras à essayer pendant la vérification.
    fn a_essayer(&self, verification: &Verification) -> BTreeSet<String> {
        let presentes = self.presentes();
        if verification.etendue {
            return presentes.into_iter().collect();
        }
        let mut ids = self.cameras_du_modele();
        ids.extend(self.preferences.camera_preferee.clone());
        ids.retain(|id| presentes.contains(id));
        ids
    }

    fn avancer_verification(&mut self) {
        let Some(Modale::Verification(verification)) = &self.modale else { return };
        let mut verification = verification.clone();
        let a_remplacer: Vec<String> = self
            .cameras_du_modele()
            .into_iter()
            .filter(|id| !verification.choix.contains_key(id))
            .collect();
        if !a_remplacer.is_empty() {
            let delai = verification.debut.elapsed() > ATTENTE_CAMERAS;
            if !self.publication.recherche_faite && !delai {
                return;
            }
            let essayees = self.a_essayer(&verification);
            let etat = |id: &String| self.publication.etats.get(id);
            let attendue = |id: &String| matches!(etat(id), None | Some(cameras::Etat::Ouverture));
            if essayees.iter().any(attendue) && !delai {
                return;
            }
            let utilisables: Vec<String> = essayees
                .into_iter()
                .filter(|id| etat(id) == Some(&cameras::Etat::Active))
                .collect();
            let preferee = self.preferences.camera_preferee.clone();
            for memorisee in a_remplacer {
                let directe = [Some(&memorisee), preferee.as_ref()]
                    .into_iter()
                    .flatten()
                    .find(|id| utilisables.contains(id));
                if let Some(id) = directe {
                    let id = id.clone();
                    verification.choix.insert(memorisee, id);
                    continue;
                }
                if !verification.etendue {
                    // Il faut savoir quelles autres caméras sont libres.
                    verification.etendue = true;
                    verification.debut = Instant::now();
                    self.modale = Some(Modale::Verification(verification));
                    return;
                }
                match cameras::choisir(&memorisee, preferee.as_deref(), &utilisables) {
                    Choix::Prendre(id) => {
                        verification.choix.insert(memorisee, id);
                    }
                    Choix::Demander(candidates) => {
                        self.modale = Some(Modale::ChoixCamera {
                            verification,
                            choisie: candidates[0].clone(),
                            memorisee,
                            candidates,
                        });
                        return;
                    }
                    Choix::Aucune => {
                        self.sans_camera(verification, memorisee);
                        return;
                    }
                }
            }
        }
        self.modale = None;
        self.lancer(verification);
    }

    fn sans_camera(&mut self, verification: Verification, memorisee: String) {
        match verification.but {
            But::Diffuser(_) => {
                self.modale = Some(Modale::SansCamera { verification, memorisee });
            }
            But::Passer { .. } => {
                self.modale = None;
                self.message(
                    "Aucune caméra disponible pour ce modèle. Le projecteur garde le modèle en \
                     cours.",
                    None,
                );
            }
        }
    }

    fn lancer(&mut self, verification: Verification) {
        for (memorisee, choisie) in &verification.choix {
            if memorisee != choisie {
                let nom = |id: &String| {
                    self.preferences.nom_camera(id).unwrap_or("Caméra inconnue").to_string()
                };
                let texte = format!(
                    "« {} » n’est pas disponible : « {} » la remplace.",
                    nom(memorisee),
                    nom(choisie)
                );
                self.message(texte, None);
            }
        }
        let elements = self.resoudre(&self.document, &verification.choix);
        let programme = self.document.id;
        match verification.but {
            But::Diffuser(ecran) => {
                self.antenne = Some(Antenne {
                    document: self.document.clone(),
                    ecran: ecran.clone(),
                    suivant: None,
                    attente: None,
                    manuel: None,
                });
                self.actions.push(Action::Diffuser { ecran, programme, elements });
            }
            But::Passer { immediat } => {
                let transition = self.preferences.transition;
                if let Some(antenne) = &mut self.antenne {
                    antenne.suivant = Some((self.document.clone(), immediat));
                    let commande = Commande::PasserA { programme, elements, transition, immediat };
                    self.envoyer(commande);
                }
            }
        }
    }

    fn annuler_passage(&mut self) {
        if let Some(antenne) = &mut self.antenne {
            antenne.suivant = None;
            self.envoyer(Commande::AnnulerPassage);
        }
    }

    // --- Suivi du moteur -----------------------------------------------------------------------

    fn suivre(&mut self, publication: Publication) {
        self.publication = publication;
        // Le modèle attendu est passé au projecteur.
        let programme = self.publication.antenne.as_ref().map(|canal| canal.programme);
        if let Some(antenne) = &mut self.antenne
            && antenne.suivant.as_ref().is_some_and(|(d, _)| Some(d.id) == programme)
            && let Some((document, _)) = antenne.suivant.take()
        {
            antenne.document = document;
        }
        self.suivre_manuel();
        let presents: Vec<String> =
            self.publication.telephones.iter().map(|t| t.id.clone()).collect();
        *self.telephones_presents.lock().unwrap() = presents.clone();
        self.proposer_maj_telephones(&presents);
        self.reprendre_photomatons();
        self.tirer_photos_usb();
        for evenement in std::mem::take(&mut self.publication.evenements) {
            if !self.annoncer_manuel(&evenement) {
                self.annoncer(evenement);
            }
        }
        self.reprendre_telephones();
    }

    /// Quand un téléphone branché a besoin de FestiCam Caméra plus récent, le message le propose.
    /// L’installation n’est jamais lancée toute seule.
    fn proposer_maj_telephones(&mut self, presents: &[String]) {
        self.telephones_maj_proposes.retain(|id| presents.iter().any(|present| present == id));
        let besoin = self.publication.telephones.iter().any(|telephone| {
            telephone.mise_a_jour && !self.telephones_maj_proposes.contains(&telephone.id)
        });
        if !besoin {
            return;
        }
        for telephone in &self.publication.telephones {
            if telephone.mise_a_jour {
                self.telephones_maj_proposes.insert(telephone.id.clone());
            }
        }
        self.message(MESSAGE_MAJ_TELEPHONE, None);
    }

    /// Redonne à chaque téléphone revenu ses réglages retenus, ou retient ceux qu'il annonce.
    fn reprendre_telephones(&mut self) {
        let telephones = self.publication.telephones.clone();
        let relies: BTreeSet<String> = telephones
            .iter()
            .filter(|t| t.situation == festicam_telephones::Situation::Relie)
            .map(|t| t.id.clone())
            .collect();
        self.telephones_repris.retain(|id| relies.contains(id));
        for telephone in telephones {
            if telephone.situation != festicam_telephones::Situation::Relie {
                continue;
            }
            let Some(etat) = telephone.etat.as_ref() else { continue };
            if !self.telephones_repris.insert(telephone.id.clone()) {
                continue;
            }
            match self.preferences.telephones.get(&telephone.id) {
                Some(gardes) => {
                    if let Some(reglage) = gardes.ecart(etat) {
                        self.envoyer(Commande::ReglerTelephone {
                            id: telephone.id.clone(),
                            reglage,
                        });
                    }
                }
                None => {
                    let gardes = crate::preferences::ReglagesTelephone::depuis(etat);
                    self.preferences.telephones.insert(telephone.id.clone(), gardes);
                }
            }
        }
    }

    fn annoncer(&mut self, evenement: Evenement) {
        let trouver = |id: u64| {
            let antenne = self.antenne.iter().flat_map(|a| {
                std::iter::once(&a.document).chain(a.suivant.iter().map(|(document, _)| document))
            });
            let mut documents = std::iter::once(&self.document).chain(antenne);
            documents
                .find_map(|d| d.modele.elements.iter().find(|e| e.id == id))
                .map(|e| (self.nom_element(e), matches!(e.source, Source::Camera { .. })))
        };
        match evenement {
            Evenement::Saute { element, raison } => {
                let Some((nom, camera)) = trouver(element) else { return };
                let texte = if camera {
                    format!("« {nom} » : caméra {raison}. Elle reviendra à son tour.")
                } else {
                    format!("« {nom} » est sauté : {raison}.")
                };
                self.message(texte, Some(element));
            }
            Evenement::FichierIgnore { element, fichier, raison } => {
                let Some((nom, _)) = trouver(element) else { return };
                let texte = format!("« {fichier} », dans « {nom} », est sauté : {raison}.");
                self.message(texte, Some(element));
            }
            Evenement::Retabli { element } => {
                self.messages.retain(|m| m.element != Some(element));
            }
            Evenement::ReleveImpossible => {
                if let Some(antenne) = &mut self.antenne {
                    antenne.suivant = None;
                }
                self.message(
                    "Rien n’est disponible dans ce modèle. Le projecteur garde le modèle en cours.",
                    None,
                );
            }
        }
    }

    /// Transmet au moteur ce qui a changé depuis la dernière image.
    fn synchroniser(&mut self) {
        let mut connues: BTreeSet<String> = self.preferences.cameras.keys().cloned().collect();
        connues.extend(self.cameras_du_modele());
        if connues != self.dernieres_connues {
            self.dernieres_connues.clone_from(&connues);
            self.envoyer(Commande::CamerasConnues(connues));
        }
        let mut voulues = BTreeSet::new();
        if self.groupe == Groupe::Cameras {
            voulues.extend(
                self.publication
                    .cameras
                    .iter()
                    .filter(|camera| self.preferences.camera_ajoutee(&camera.id))
                    .map(|camera| camera.id.clone()),
            );
        }
        if let Some(Modale::Verification(verification)) = &self.modale {
            voulues.extend(self.a_essayer(verification));
        }
        if voulues != self.dernieres_voulues {
            self.dernieres_voulues.clone_from(&voulues);
            self.envoyer(Commande::CamerasVoulues(voulues));
        }
        let duree = self.preferences.duree_transition;
        if self.derniere_duree.replace(duree) != Some(duree) {
            self.envoyer(Commande::Transitions(duree));
        }
        // Le modèle diffusé est déjà lu pour le projecteur : inutile de l'ouvrir deux fois.
        let apercu = if self.verrouille() {
            Vec::new()
        } else {
            self.resoudre(&self.document, &HashMap::new())
        };
        let memes_reperes = apercu.len() == self.dernier_apercu.len()
            && apercu.iter().zip(&self.dernier_apercu).all(|(a, b)| a.id == b.id);
        if !memes_reperes || apercu != self.dernier_apercu {
            self.dernier_apercu.clone_from(&apercu);
            self.envoyer(Commande::Apercu(apercu));
            self.rafraichir_suivant();
        }
        if self.preferences != self.preferences_enregistrees {
            self.preferences.enregistrer();
            self.preferences_enregistrees = self.preferences.clone();
        }
    }

    /// Le modèle qui attend son tour reste modifiable : le moteur reçoit sa dernière version.
    fn rafraichir_suivant(&mut self) {
        let Some(antenne) = &mut self.antenne else { return };
        let Some((document, immediat)) = &mut antenne.suivant else { return };
        if document.id != self.document.id
            || document.modele.elements == self.document.modele.elements
        {
            return;
        }
        *document = self.document.clone();
        let immediat = *immediat;
        if self.document.modele.elements.is_empty() {
            self.annuler_passage();
        } else {
            self.verifier(But::Passer { immediat });
        }
    }

    // --- Dessin --------------------------------------------------------------------------------

    pub fn afficher(
        &mut self,
        ui: &mut Ui,
        publication: Publication,
        images: &Images,
    ) -> Vec<Action> {
        self.suivre(publication);
        self.recevoir_fichiers();
        self.recevoir_imports();
        self.suivre_photomaton();
        self.suivre_mise_a_jour();
        if self.mise_a_jour_reception.is_some() || self.mise_a_jour_auto {
            ui.ctx().request_repaint();
        }
        self.vignettes.recevoir(ui.ctx());
        self.avancer_verification();
        self.raccourcis(ui);

        let cadre = |couleur| egui::Frame::new().fill(couleur);
        Panel::top("entete")
            .exact_size(36.0)
            .frame(cadre(style::CADRE).inner_margin(egui::Margin::symmetric(10, 0)))
            .show(ui, |ui| self.entete(ui));
        if self.en_manuel() {
            Panel::top("manuel")
                .frame(cadre(style::RELIEF).inner_margin(egui::Margin::symmetric(10, 5)))
                .show(ui, |ui| self.bande_manuelle(ui));
        }
        if !self.messages.is_empty() {
            Panel::top("messages")
                .frame(cadre(style::RELIEF).inner_margin(egui::Margin::symmetric(10, 5)))
                .show(ui, |ui| self.bandeau(ui));
        }
        Panel::bottom("timeline")
            .exact_size(timeline::HAUTEUR)
            .frame(cadre(style::CADRE))
            .show(ui, |ui| self.timeline(ui, images));
        let moitie = ui.available_width() / 2.0;
        Panel::left("sources")
            .exact_size(moitie)
            .resizable(false)
            .frame(cadre(style::CADRE))
            .show(ui, |ui| self.sources(ui, images));
        egui::CentralPanel::default()
            .frame(cadre(style::FOND))
            .show(ui, |ui| self.apercu(ui, images));
        self.modales(ui.ctx());
        self.synchroniser();
        std::mem::take(&mut self.actions)
    }

    fn raccourcis(&mut self, ui: &Ui) {
        let ctx = ui.ctx().clone();
        let deposes: Vec<PathBuf> =
            ctx.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).collect());
        if !deposes.is_empty() {
            self.ajouter_sources(deposes);
        }
        if self.modale.is_some() {
            return;
        }
        let touche = |modificateurs, touche| {
            ctx.input_mut(|i| i.consume_shortcut(&KeyboardShortcut::new(modificateurs, touche)))
        };
        if touche(Modifiers::COMMAND, Key::N) {
            self.demander(Suite::Nouveau);
        }
        if touche(Modifiers::COMMAND, Key::O) {
            self.demander(Suite::Ouvrir);
        }
        if touche(Modifiers::COMMAND, Key::S) {
            self.enregistrer(None);
        }
        if touche(Modifiers::COMMAND, Key::Z) {
            self.annuler();
        }
        if touche(Modifiers::COMMAND, Key::Y) {
            self.retablir();
        }
        if ctx.egui_wants_keyboard_input() {
            return;
        }
        if self.en_diffusion() && touche(Modifiers::NONE, Key::Escape) {
            self.arreter();
        }
        self.touches_manuelles(&ctx);
        if touche(Modifiers::NONE, Key::Space) {
            self.basculer_lecture();
        }
        if let Some(id) = self.selection
            && (touche(Modifiers::NONE, Key::Delete) || touche(Modifiers::NONE, Key::Backspace))
        {
            self.demander_suppression_timeline(id);
        }
    }

    fn basculer_lecture(&mut self) {
        if self.verrouille() || self.document.modele.elements.is_empty() {
            return;
        }
        let en_marche = self.canal().is_some_and(|canal| canal.en_marche);
        self.envoyer(if en_marche { Commande::Pause } else { Commande::Lire });
    }

    fn entete(&mut self, ui: &mut Ui) {
        ui.horizontal_centered(|ui| {
            ui.label(style::titre("FestiCam"));
            ui.visuals_mut().button_frame = false;
            let verrouille = self.verrouille();
            ui.menu_button(style::titre("Modèle"), |ui| {
                ui.set_min_width(190.0);
                let raccourci = |touche| {
                    ui.ctx().format_shortcut(&KeyboardShortcut::new(Modifiers::COMMAND, touche))
                };
                let entrees = [Key::N, Key::O, Key::S].map(raccourci);
                if ui.add(egui::Button::new("Nouveau").shortcut_text(&entrees[0])).clicked() {
                    self.demander(Suite::Nouveau);
                }
                if ui.add(egui::Button::new("Ouvrir").shortcut_text(&entrees[1])).clicked() {
                    self.demander(Suite::Ouvrir);
                }
                if ui.add(egui::Button::new("Sauvegarder").shortcut_text(&entrees[2])).clicked() {
                    self.enregistrer(None);
                }
            });
            ui.menu_button("Édition", |ui| {
                ui.set_min_width(150.0);
                let annuler =
                    ui.ctx().format_shortcut(&KeyboardShortcut::new(Modifiers::COMMAND, Key::Z));
                let retablir =
                    ui.ctx().format_shortcut(&KeyboardShortcut::new(Modifiers::COMMAND, Key::Y));
                ui.add_enabled_ui(!self.historique.is_empty() && !verrouille, |ui| {
                    if ui.add(egui::Button::new("Annuler").shortcut_text(&annuler)).clicked() {
                        self.annuler();
                    }
                });
                ui.add_enabled_ui(!self.a_retablir.is_empty() && !verrouille, |ui| {
                    if ui.add(egui::Button::new("Rétablir").shortcut_text(&retablir)).clicked() {
                        self.retablir();
                    }
                });
                ui.separator();
                let choisi = self.selection.filter(|_| !verrouille);
                ui.add_enabled_ui(choisi.is_some(), |ui| {
                    if ui.button("Propriétés").clicked()
                        && let Some(id) = choisi
                    {
                        self.ouvrir_proprietes(id);
                    }
                    if ui.add(egui::Button::new("Supprimer").shortcut_text("Suppr")).clicked()
                        && let Some(id) = choisi
                    {
                        self.demander_suppression_timeline(id);
                    }
                });
            });
            ui.menu_button("Affichage", |ui| {
                ui.set_min_width(190.0);
                for (texte, facteur) in
                    [("Agrandir la timeline", 1.5), ("Réduire la timeline", 0.66)]
                {
                    if ui.button(texte).clicked() {
                        self.zoom = Some(self.zoom_actuel(ui.ctx()) * facteur);
                    }
                }
                if ui.button("Voir tout le modèle").clicked() {
                    self.zoom = None;
                }
            });
            if ui.button(style::titre("Paramètres")).clicked() {
                self.ouvrir_parametres();
            }
            ui.visuals_mut().button_frame = true;
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                self.commandes(ui);
                let libelle = self.mise_a_jour.libelle_bouton();
                let bouton = if matches!(
                    self.mise_a_jour,
                    crate::mise_a_jour::Etat::Disponible { .. }
                        | crate::mise_a_jour::Etat::Prete { .. }
                ) {
                    style::bouton_principal(libelle)
                } else {
                    egui::Button::new(libelle)
                };
                if ui.add(bouton).clicked() {
                    self.ouvrir_mise_a_jour();
                }
            });
        });
    }

    /// Partie droite de l'en-tête : diffuser, arrêter, et rappel du modèle au projecteur.
    fn commandes(&mut self, ui: &mut Ui) {
        let Some(antenne) = &self.antenne else {
            let vide = self.document.modele.elements.is_empty();
            let bouton = ui
                .add_enabled(!vide, style::bouton_principal("Diffuser"))
                .on_disabled_hover_text("Ajoutez d’abord une source à la timeline.");
            if bouton.clicked() {
                self.modale = Some(Modale::ChoixEcran {
                    rang: crate::ecrans::proposer(
                        &self.ecrans,
                        self.preferences.ecran_projecteur.as_ref(),
                        self.ecran_editeur.as_ref(),
                    ),
                });
            }
            ui.label(style::discret(self.document.modele.nom.clone()));
            return;
        };
        let nom = antenne.document.modele.nom.clone();
        let attente = antenne.attente.is_some();
        if ui.add(style::bouton_principal("Arrêter")).on_hover_text("Échap").clicked() {
            self.arreter();
            return;
        }
        self.bouton_manuel(ui);
        let texte = if attente {
            egui::RichText::new("En attente du projecteur").size(12.0).color(style::ALERTE)
        } else {
            let nom = self.source_manuelle().unwrap_or(nom);
            egui::RichText::new(format!("Au projecteur : {nom}")).size(12.0).color(style::TEXTE)
        };
        if self.verrouille() {
            ui.label(texte);
        } else if ui.button(texte).on_hover_text("Revenir au modèle diffusé").clicked() {
            self.demander(Suite::ModeleDiffuse);
        }
        let (point, _) = ui.allocate_exact_size(egui::Vec2::splat(8.0), egui::Sense::hover());
        let couleur = if attente { style::ALERTE } else { style::DIRECT };
        ui.painter().circle_filled(point.center(), 4.0, couleur);
    }

    fn bandeau(&mut self, ui: &mut Ui) {
        let mut fermee = None;
        for (rang, message) in self.messages.iter().enumerate() {
            ui.horizontal(|ui| {
                let (point, _) =
                    ui.allocate_exact_size(egui::vec2(6.0, 16.0), egui::Sense::hover());
                ui.painter().circle_filled(point.center(), 3.0, style::ALERTE);
                ui.label(egui::RichText::new(&message.texte).size(12.0));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if style::bouton_fermer(ui).clicked() {
                        fermee = Some(rang);
                    }
                });
            });
        }
        if let Some(rang) = fermee {
            self.messages.remove(rang);
        }
    }

    pub fn demander_fermeture(&mut self) {
        self.demander(Suite::Quitter);
    }

    pub(super) fn choisir_destination_photomaton(&mut self) {
        self.choisir_fichiers(Demande::DestinationPhotomaton);
    }

    fn reprendre_photomatons(&mut self) {
        if self.photomatons_repris {
            return;
        }
        self.photomatons_repris = true;
        let presents = self.telephones_presents.lock().unwrap().clone();
        let fiches = self.preferences.photomatons.clone();
        for fiche in fiches {
            if presents.iter().any(|id| id == &fiche.telephone) {
                self.demarrer_photomaton(fiche);
            }
        }
    }

    pub(super) fn demarrer_photomaton(&mut self, mut fiche: crate::photomaton::Fiche) {
        if self.photomatons.contains_key(&fiche.id) {
            return;
        }
        fiche.dossier_telephone = crate::photomaton::dossier_photos_telephone(&fiche.telephone);
        let _ = std::fs::create_dir_all(&fiche.destination);
        let presents = self.telephones_presents.clone();
        let surveillance = crate::photomaton::Surveillance::lancer(
            fiche.clone(),
            std::sync::Arc::new(move || presents.lock().unwrap().clone()),
            self.photomaton_envoi.clone(),
        );
        self.photomatons.insert(
            fiche.id.clone(),
            (surveillance, crate::photomaton::Etat { actif: true, recus: 0, message: None }),
        );
        if let Some(enregistree) =
            self.preferences.photomatons.iter_mut().find(|f| f.id == fiche.id)
        {
            *enregistree = fiche;
        } else {
            self.preferences.photomatons.push(fiche);
        }
    }

    pub(super) fn arreter_photomaton(&mut self, id: &str) {
        if let Some((surveillance, etat)) = self.photomatons.get_mut(id) {
            surveillance.arreter();
            etat.actif = false;
        }
        self.photomatons.remove(id);
    }

    fn suivre_photomaton(&mut self) {
        while let Ok(evenement) = self.photomaton_reception.try_recv() {
            match evenement {
                crate::photomaton::Evenement::Fichier { id } => {
                    if let Some((_, etat)) = self.photomatons.get_mut(&id) {
                        etat.recus += 1;
                    }
                    if let Some(fiche) = self.preferences.photomatons.iter().find(|f| f.id == id) {
                        self.vignettes.oublier(&fiche.destination);
                    }
                }
                crate::photomaton::Evenement::Arrete { id, raison } => {
                    self.photomatons.remove(&id);
                    self.message(raison, None);
                }
            }
        }
    }

    fn suivre_mise_a_jour(&mut self) {
        if let Some(reception) = &self.mise_a_jour_reception {
            loop {
                match reception.try_recv() {
                    Ok(etat) => self.mise_a_jour = etat,
                    Err(std::sync::mpsc::TryRecvError::Empty) => break,
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                        self.mise_a_jour_reception = None;
                        break;
                    }
                }
            }
        }
        self.avancer_mise_a_jour_auto();
    }

    /// Au démarrage seulement : s’il existe une publication plus récente, l’installer et relancer.
    fn avancer_mise_a_jour_auto(&mut self) {
        if !self.mise_a_jour_auto {
            return;
        }
        match self.mise_a_jour.clone() {
            crate::mise_a_jour::Etat::Disponible { fichier, url, .. } => {
                self.demarrer_telechargement(fichier, url);
            }
            crate::mise_a_jour::Etat::Prete { chemin } => {
                self.mise_a_jour_auto = false;
                match crate::mise_a_jour::installer_et_relancer(&chemin) {
                    Ok(()) => self.actions.push(Action::Quitter),
                    Err(erreur) => self.message(&erreur, None),
                }
            }
            crate::mise_a_jour::Etat::AJour | crate::mise_a_jour::Etat::Indisponible
                if self.mise_a_jour_reception.is_none() =>
            {
                self.mise_a_jour_auto = false;
            }
            _ => {}
        }
    }

    pub(super) fn ouvrir_mise_a_jour(&mut self) {
        self.modale = Some(modales::Modale::MiseAJour);
        if matches!(
            self.mise_a_jour,
            crate::mise_a_jour::Etat::AJour | crate::mise_a_jour::Etat::Indisponible
        ) && self.mise_a_jour_reception.is_none()
        {
            self.mise_a_jour_reception = Some(crate::mise_a_jour::verifier());
        }
    }

    pub(super) fn agir_mise_a_jour(&mut self) {
        match self.mise_a_jour.clone() {
            crate::mise_a_jour::Etat::Disponible { fichier, url, .. } => {
                self.demarrer_telechargement(fichier, url);
            }
            crate::mise_a_jour::Etat::Prete { .. } => self.redemarrer_pour_installer(),
            crate::mise_a_jour::Etat::AJour | crate::mise_a_jour::Etat::Indisponible
                if self.mise_a_jour_reception.is_none() =>
            {
                self.mise_a_jour_reception = Some(crate::mise_a_jour::verifier());
            }
            _ => {}
        }
    }

    fn demarrer_telechargement(&mut self, fichier: String, url: String) {
        if self.mise_a_jour_reception.is_some() {
            return;
        }
        self.mise_a_jour = crate::mise_a_jour::Etat::Telechargement { pourcent: 0 };
        self.mise_a_jour_reception = Some(crate::mise_a_jour::telecharger(fichier, url));
    }

    fn redemarrer_pour_installer(&mut self) {
        let crate::mise_a_jour::Etat::Prete { chemin } = &self.mise_a_jour else { return };
        self.installateur_mise_a_jour = Some(chemin.clone());
        self.demander(Suite::Quitter);
    }

    fn tirer_photos_usb(&mut self) {
        if let Some(reception) = &self.tirage_photos
            && reception.try_recv().is_ok()
        {
            self.tirage_photos = None;
        }
        if self.tirage_photos.is_some() {
            return;
        }
        let maintenant = Instant::now();
        if self
            .dernier_tirage_photos
            .is_some_and(|dernier| maintenant.duration_since(dernier) < Duration::from_secs(3))
        {
            return;
        }
        self.dernier_tirage_photos = Some(maintenant);
        let telephones = self.publication.telephones.clone();
        if telephones.is_empty() {
            return;
        }
        let (envoi, reception) = channel();
        std::thread::spawn(move || {
            for telephone in telephones {
                let _ = crate::photomaton::tirer_photos(&telephone);
            }
            let _ = envoi.send(());
        });
        self.tirage_photos = Some(reception);
    }

    pub(super) fn etat_photomaton(&self, id: &str) -> crate::photomaton::Etat {
        self.photomatons.get(id).map(|(_, etat)| etat.clone()).unwrap_or_default()
    }

    pub(super) fn photomaton_de(
        &self,
        chemin: &std::path::Path,
    ) -> Option<&crate::photomaton::Fiche> {
        self.preferences.photomatons.iter().find(|f| f.destination == chemin)
    }

    pub(super) fn retirer_photomaton(&mut self, id: &str) {
        self.arreter_photomaton(id);
        self.preferences.photomatons.retain(|f| f.id != id);
    }
}

fn nom_modele(chemin: &Path) -> String {
    chemin.file_stem().unwrap_or_default().to_string_lossy().into_owned()
}

/// Nom de fichier sûr, ou rien si le nom ne peut pas servir.
fn nom_fichier_modele(nom: &str) -> Option<String> {
    let nom = nom.trim();
    if nom.is_empty() || nom == "." || nom == ".." {
        return None;
    }
    if nom.chars().any(|c| matches!(c, '/' | '\\' | '\0' | ':' | '*' | '?' | '"' | '<' | '>' | '|'))
    {
        return None;
    }
    Some(format!("{nom}.{EXTENSION}"))
}

fn modeles_ranges() -> Vec<PathBuf> {
    let Some(dossier) = preferences::dossier_modeles() else { return Vec::new() };
    let Ok(entrees) = std::fs::read_dir(&dossier) else { return Vec::new() };
    let mut fichiers: Vec<PathBuf> = entrees
        .flatten()
        .map(|entree| entree.path())
        .filter(|chemin| chemin.is_file() && chemin.extension().is_some_and(|e| e == EXTENSION))
        .collect();
    fichiers.sort_by_key(|chemin| nom_modele(chemin).to_lowercase());
    fichiers
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nom_de_modele_refuse_un_chemin() {
        assert_eq!(nom_fichier_modele("Soirée"), Some("Soirée.festicam".into()));
        assert_eq!(nom_fichier_modele("  "), None);
        assert_eq!(nom_fichier_modele("../ailleurs"), None);
        assert_eq!(nom_fichier_modele("a/b"), None);
    }

    #[test]
    fn message_maj_telephone_est_exact() {
        assert_eq!(MESSAGE_MAJ_TELEPHONE, "Faut le faire !!!");
    }
}
