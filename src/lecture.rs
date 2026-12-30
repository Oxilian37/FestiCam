//! Horloge de lecture : quel élément est montré, quand passer au suivant, quoi sauter.
//!
//! Ce module ne décode ni n'affiche rien. Il s'appuie sur le trait [`Sources`], que le moteur
//! réalise avec de vrais médias et que les tests simulent.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::dossier::{Fichier, Genre};
use crate::modele::{
    Cadrage, DUREE_TRANSITION_DEFAUT, Dossier, Element, LectureVideo, Ordre, Source, Transition,
    borner_duree,
};

/// Avance avec laquelle le média suivant est ouvert, pour être prêt à l'heure.
const AVANCE: f64 = 3.0;
/// Au-delà de cette attente, un média qui ne s'ouvre pas est considéré comme indisponible.
const ATTENTE_MAX: f64 = 6.0;
/// Délai entre deux essais quand aucun élément n'est disponible.
const DELAI_NOUVEL_ESSAI: f64 = 0.5;
/// En dessous de ce reste, un fichier de dossier est considéré comme montré en entier.
const RESTE_NEGLIGEABLE: f64 = 0.05;

#[derive(Clone, Debug, PartialEq)]
pub enum Contenu {
    Camera(String),
    Image(PathBuf),
    Video(PathBuf),
}

/// Un média ouvert pour être montré une fois.
#[derive(Clone, Debug, PartialEq)]
pub struct Vue {
    pub id: u64,
    pub nom: String,
    pub contenu: Contenu,
    pub cadrage: Cadrage,
    /// Position de départ dans la vidéo.
    pub depart: f64,
    /// Temps écoulé depuis que la vue est montrée.
    pub temps: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Etat {
    EnPreparation,
    Prete,
    /// La vidéo est arrivée à sa fin.
    Terminee,
    Indisponible(String),
}

pub trait Sources {
    /// Commence à ouvrir le média. Peut être appelée plusieurs fois pour la même vue.
    fn preparer(&mut self, vue: &Vue);
    fn etat(&mut self, vue: &Vue) -> Etat;
    /// Temps restant avant la fin d'une vidéo, s'il est connu.
    fn reste(&self, vue: &Vue) -> Option<f64>;
    /// Durée d'une vidéo, si elle est connue.
    fn duree(&self, vue: &Vue) -> Option<f64> {
        Some(vue.depart + vue.temps + self.reste(vue)?)
    }
    /// Contenu d'un dossier dans l'ordre de passage ; `None` tant qu'il n'est pas lu.
    /// `cle` change à chaque passage du dossier : il est donc relu à chaque fois.
    fn liste(&mut self, cle: u64, dossier: &Dossier) -> Option<Result<Vec<Fichier>, String>>;
    /// Ferme tout ce qui n'est pas cité.
    fn conserver(&mut self, vues: &[u64], listes: &[u64]);
}

#[derive(Clone, Debug, PartialEq)]
pub enum Evenement {
    Saute {
        element: u64,
        raison: String,
    },
    FichierIgnore {
        element: u64,
        fichier: String,
        raison: String,
    },
    Retabli {
        element: u64,
    },
    /// Aucun élément du modèle qui devait prendre la suite n'est disponible.
    ReleveImpossible,
}

struct DefilementDossier {
    dossier: Dossier,
    cadrage: Cadrage,
    liste: Option<Vec<Fichier>>,
    position: usize,
    courante: Option<Vue>,
    suivante: Option<(usize, Vue)>,
    /// Temps à rattraper quand la lecture commence au milieu du dossier.
    decalage: f64,
    /// Où reprendre, si le passage précédent n'a pas tout montré.
    reprise: Option<Reprise>,
    /// Fichiers montrés en entier pendant ce passage.
    montres: usize,
}

/// Endroit où un dossier s'est arrêté avant d'avoir tout montré.
#[derive(Clone)]
struct Reprise {
    liste: Vec<Fichier>,
    position: usize,
    /// Temps déjà passé dans ce fichier.
    ecoule: f64,
    /// Fichiers déjà montrés, si le passage a été interrompu.
    montres: usize,
}

/// Modèle mis de côté pendant le mode manuel.
#[derive(Clone)]
struct Interruption {
    programme: u64,
    elements: Vec<Element>,
    reprises: HashMap<PathBuf, Reprise>,
    rang: usize,
    temps: f64,
}

enum ContenuPassage {
    Simple(Vue),
    Dossier(Box<DefilementDossier>),
}

/// Un passage d'un élément à l'écran.
struct Passage {
    element: usize,
    cle: u64,
    temps: f64,
    attente: f64,
    contenu: ContenuPassage,
}

/// Une transition se déroule pendant le début de l'élément suivant : la durée totale du modèle
/// reste la somme des durées de ses éléments.
struct TransitionEnCours {
    genre: Transition,
    duree: f64,
    sortante: Vue,
    temps: f64,
}

/// Un autre modèle, ouvert d'avance pour prendre la suite sans interruption.
struct Releve {
    lecteur: Box<Lecteur>,
    /// Vrai : le modèle en cours est gardé pour y revenir.
    interrompt: bool,
    /// Vrai : dès qu'il est prêt. Faux : à la fin de l'élément en cours.
    immediate: bool,
    transition: Transition,
}

pub struct Composition<'a> {
    pub principale: Option<&'a Vue>,
    /// Vue qui s'en va, genre de transition et avancement de 0 à 1.
    pub sortante: Option<(&'a Vue, Transition, f64)>,
}

pub struct Lecteur {
    elements: Vec<Element>,
    duree_transition: f64,
    /// Dossiers inachevés, par chemin : deux blocs du même dossier partagent la reprise.
    reprises: HashMap<PathBuf, Reprise>,
    en_marche: bool,
    courant: Option<Passage>,
    prochain: Option<Passage>,
    transition: Option<TransitionEnCours>,
    /// Élément à essayer en premier quand rien n'est affiché.
    depart: usize,
    delai: f64,
    signales: HashMap<u64, String>,
    fichiers_signales: HashSet<(u64, String)>,
    evenements: Vec<Evenement>,
    releve: Option<Releve>,
    /// Numéro du modèle lu, donné par l'appelant.
    programme: u64,
    /// Présent en mode manuel.
    interrompu: Option<Box<Interruption>>,
    /// Le mode manuel commence à la prochaine image.
    garder: bool,
}

impl Default for Lecteur {
    fn default() -> Self {
        Self {
            elements: Vec::new(),
            duree_transition: DUREE_TRANSITION_DEFAUT,
            reprises: HashMap::new(),
            en_marche: false,
            courant: None,
            prochain: None,
            transition: None,
            depart: 0,
            delai: 0.0,
            signales: HashMap::new(),
            fichiers_signales: HashSet::new(),
            evenements: Vec::new(),
            releve: None,
            programme: 0,
            interrompu: None,
            garder: false,
        }
    }
}

impl Lecteur {
    /// Durée des transitions qui n'ont pas la leur.
    pub fn definir_duree_transition(&mut self, secondes: f64) {
        self.duree_transition = secondes;
    }

    pub fn en_marche(&self) -> bool {
        self.en_marche
    }

    pub fn demarrer(&mut self) {
        self.en_marche = true;
    }

    pub fn mettre_en_pause(&mut self) {
        self.en_marche = false;
        self.transition = None;
        self.prochain = None;
    }

    /// Repart de zéro sur le premier élément : début d'une diffusion.
    pub fn demarrer_du_debut(&mut self) {
        self.vider();
        self.reprises.clear();
        self.signales.clear();
        self.fichiers_signales.clear();
        self.en_marche = true;
    }

    pub fn programme(&self) -> u64 {
        self.programme
    }

    pub fn definir_programme(&mut self, programme: u64) {
        self.programme = programme;
    }

    /// Prépare un autre modèle. Il prendra la suite depuis son début une fois prêt, à la fin de
    /// l'élément en cours ou immédiatement. En attendant, la lecture ne change pas.
    pub fn preparer_releve(
        &mut self,
        programme: u64,
        elements: Vec<Element>,
        transition: Transition,
        immediate: bool,
    ) {
        if let Some(releve) = &mut self.releve
            && releve.lecteur.programme == programme
            && releve.lecteur.elements == elements
        {
            // Même modèle : seul le moment du passage change, rien n'est rechargé.
            releve.immediate = immediate;
            releve.transition = transition;
            return;
        }
        let mut lecteur = Lecteur { programme, en_marche: true, ..Default::default() };
        lecteur.definir_duree_transition(self.duree_transition);
        lecteur.definir(elements);
        self.releve =
            Some(Releve { lecteur: Box::new(lecteur), interrompt: false, immediate, transition });
    }

    /// Passe en mode manuel sans changer l'image : l'élément en cours reste à l'écran jusqu'au
    /// prochain choix. Une vidéo boucle, un dossier continue de défiler.
    pub fn garder(&mut self) {
        self.garder = true;
    }

    fn garder_l_element(&mut self, sources: &mut impl Sources) {
        if self.interrompu.is_some() || self.elements.is_empty() {
            return;
        }
        (self.releve, self.prochain) = (None, None);
        let passage = self.courant.take();
        self.interrompu = Some(Box::new(self.interrompre(passage.as_ref(), sources)));
        let rang = passage.as_ref().map_or(self.depart, |p| p.element);
        let element = Element {
            duree: f64::INFINITY,
            transition: Transition::Coupe,
            ..self.elements[rang].clone()
        };
        self.programme = element.id;
        self.elements = vec![element];
        self.depart = 0;
        self.courant = passage.map(|p| Passage { element: 0, ..p });
    }

    /// Montre une source tout de suite et la garde à l'écran. Le modèle en cours est mis de côté.
    /// Une vidéo boucle, un dossier défile sans fin.
    pub fn montrer(&mut self, element: Element, transition: Transition) {
        let programme = element.id;
        let element = Element { duree: f64::INFINITY, transition: Transition::Coupe, ..element };
        self.releve = None;
        self.preparer_releve(programme, vec![element], transition, true);
        if let Some(releve) = &mut self.releve {
            releve.interrompt = true;
        }
    }

    /// Quitte le mode manuel : le modèle mis de côté reprend à l'élément interrompu.
    pub fn revenir(&mut self, transition: Transition) {
        self.releve = None;
        self.garder = false;
        let Some(interruption) = self.interrompu.as_deref().cloned() else { return };
        let Interruption { programme, elements, reprises, rang, temps } = interruption;
        self.preparer_releve(programme, elements, transition, true);
        if let Some(Releve { lecteur, .. }) = &mut self.releve {
            lecteur.reprises = reprises;
            lecteur.depart = rang;
            lecteur.prochain = Some(lecteur.nouveau_passage(rang, temps));
        }
    }

    pub fn en_manuel(&self) -> bool {
        self.interrompu.is_some()
    }

    fn interrompre(&self, passage: Option<&Passage>, sources: &mut impl Sources) -> Interruption {
        let mut reprises = self.reprises.clone();
        let (rang, temps) = match passage {
            Some(passage) => {
                if let Some(chemin) = chemin_dossier(&self.elements[passage.element]) {
                    match passage.arret(sources) {
                        Some(reprise) => reprises.insert(chemin, reprise),
                        None => reprises.remove(&chemin),
                    };
                }
                (passage.element, passage.temps)
            }
            None => (self.depart, 0.0),
        };
        let (programme, elements) = (self.programme, self.elements.clone());
        Interruption { programme, elements, reprises, rang, temps }
    }

    pub fn annuler_releve(&mut self) {
        self.releve = None;
    }

    /// Fait avancer la préparation de la relève. Renvoie vrai si elle peut passer maintenant.
    fn releve_prete(&mut self, dt: f64, sources: &mut impl Sources) -> bool {
        let Some(releve) = &mut self.releve else { return false };
        let lecteur = &mut releve.lecteur;
        if !lecteur.elements.is_empty() {
            lecteur.chercher_prochain(lecteur.depart, None, dt, sources);
        }
        self.evenements.append(&mut lecteur.evenements);
        let Some(mut prochain) = lecteur.prochain.take() else {
            self.releve = None;
            self.evenements.push(Evenement::ReleveImpossible);
            return false;
        };
        let prete = lecteur.preparer(&mut prochain, sources) == Etat::Prete;
        lecteur.prochain = Some(prochain);
        prete
    }

    /// Remplace ce lecteur par la relève, qui commence par une transition depuis l'image en place.
    fn passer_la_main(&mut self, ancien: Option<Passage>, sources: &mut impl Sources) {
        let Some(releve) = self.releve.take() else { return };
        let mut lecteur = *releve.lecteur;
        if releve.interrompt {
            lecteur.interrompu = match self.interrompu.take() {
                Some(deja) => Some(deja),
                None => Some(Box::new(self.interrompre(ancien.as_ref(), sources))),
            };
        }
        lecteur.evenements = std::mem::take(&mut self.evenements);
        lecteur.duree_transition = self.duree_transition;
        lecteur.enchainer(None, 0.0, sources);
        if let (Some(sortante), Some(arrivant)) =
            (ancien.and_then(Passage::en_vue), &lecteur.courant)
            && releve.transition != Transition::Coupe
        {
            let duree = lecteur.duree_transition.min(lecteur.elements[arrivant.element].duree);
            let genre = releve.transition;
            lecteur.transition = Some(TransitionEnCours { genre, duree, sortante, temps: 0.0 });
        }
        *self = lecteur;
    }

    fn vider(&mut self) {
        self.courant = None;
        self.prochain = None;
        self.transition = None;
        self.depart = 0;
        self.delai = 0.0;
    }

    pub fn evenements(&mut self) -> Vec<Evenement> {
        std::mem::take(&mut self.evenements)
    }

    pub fn composition(&self) -> Composition<'_> {
        Composition {
            principale: self.courant.as_ref().and_then(Passage::vue),
            sortante: self
                .transition
                .as_ref()
                .map(|t| (&t.sortante, t.genre, (t.temps / t.duree).clamp(0.0, 1.0))),
        }
    }

    /// Élément montré, et position dans le modèle en secondes.
    /// En mode manuel, c'est l'endroit où le modèle a été interrompu.
    pub fn position(&self) -> Option<(usize, f64)> {
        let (elements, rang, temps) = match (&self.interrompu, &self.courant) {
            (Some(i), _) => (&i.elements, i.rang, i.temps),
            (None, Some(passage)) => (&self.elements, passage.element, passage.temps),
            (None, None) => return None,
        };
        let avant: f64 = elements[..rang].iter().map(|e| e.duree).sum();
        Some((rang, avant + temps.min(elements[rang].duree)))
    }

    /// Remplace le modèle sans couper ce qui est affiché quand l'élément montré n'a pas changé.
    pub fn definir(&mut self, elements: Vec<Element>) {
        let anciens = std::mem::replace(&mut self.elements, elements);
        self.prochain = None;
        self.signales.retain(|id, _| self.elements.iter().any(|e| e.id == *id));
        // Un dossier dont les réglages ont changé repart de son premier fichier.
        self.reprises.retain(|chemin, _| {
            let actuelles = sources_du_dossier(&self.elements, chemin);
            let anciennes = sources_du_dossier(&anciens, chemin);
            !actuelles.is_empty() && actuelles.iter().all(|source| anciennes.contains(source))
        });
        let Some(mut passage) = self.courant.take() else {
            self.depart = self.depart.min(self.elements.len().saturating_sub(1));
            return;
        };
        let ancien = &anciens[passage.element];
        match self.elements.iter().position(|e| e.id == ancien.id) {
            Some(index) if self.elements[index].source == ancien.source => {
                let element = &self.elements[index];
                passage.element = index;
                passage.temps = passage.temps.min(element.duree);
                passage.definir_cadrage(element.cadrage);
                self.courant = Some(passage);
            }
            Some(index) => self.aller_a(index, passage.temps),
            None if self.elements.is_empty() => self.vider(),
            None => self.aller_a(passage.element.min(self.elements.len() - 1), 0.0),
        }
    }

    /// Place la tête de lecture dans un élément.
    pub fn aller_a(&mut self, index: usize, temps: f64) {
        self.vider();
        let Some(duree) = self.elements.get(index).map(|element| element.duree) else { return };
        let temps = temps.clamp(0.0, duree);
        if let Some(chemin) = self.elements.get(index).and_then(chemin_dossier) {
            self.reprises.remove(&chemin);
        }
        self.courant = Some(self.nouveau_passage(index, temps));
        self.depart = index;
    }

    pub fn avancer(&mut self, dt: f64, sources: &mut impl Sources) {
        if std::mem::take(&mut self.garder) {
            self.garder_l_element(sources);
        }
        if self.elements.is_empty() {
            self.vider();
        } else if self.en_marche {
            self.avancer_lecture(dt, sources);
        } else {
            self.preparer_arret_sur_image(sources);
        }
        let (mut vues, mut listes) = (Vec::new(), Vec::new());
        vues.extend(self.transition.iter().map(|t| t.sortante.id));
        let releve = self.releve.as_ref().and_then(|r| r.lecteur.prochain.as_ref());
        for passage in self.courant.iter().chain(&self.prochain).chain(releve) {
            passage.citer(&mut vues, &mut listes);
        }
        sources.conserver(&vues, &listes);
    }

    fn preparer_arret_sur_image(&mut self, sources: &mut impl Sources) {
        if self.courant.is_none() {
            self.aller_a(self.depart, 0.0);
        }
        let Some(mut passage) = self.courant.take() else { return };
        let etat = self.preparer(&mut passage, sources);
        self.noter(passage.element, &etat);
        self.courant = Some(passage);
    }

    fn avancer_lecture(&mut self, dt: f64, sources: &mut impl Sources) {
        if let Some(transition) = &mut self.transition {
            transition.temps += dt;
            transition.sortante.temps += dt;
            if transition.temps >= transition.duree {
                self.transition = None;
            }
        }

        let releve_prete = self.releve_prete(dt, sources);
        let Some(mut passage) = self.courant.take() else {
            if releve_prete {
                self.passer_la_main(None, sources);
                return;
            }
            self.delai -= dt;
            if self.delai <= 0.0 {
                self.chercher_prochain(self.depart, None, dt, sources);
                match &self.prochain {
                    Some(_) => self.enchainer(None, 0.0, sources),
                    None => self.delai = DELAI_NOUVEL_ESSAI,
                }
            }
            return;
        };

        let duree = self.elements[passage.element].duree;
        let etat = self.preparer(&mut passage, sources);
        // Un média pas encore prêt ne consomme pas la durée de l'élément.
        if etat == Etat::EnPreparation {
            passage.attente += dt;
        } else {
            passage.attente = 0.0;
            passage.temps += dt;
            self.defiler(&mut passage, dt, sources);
        }
        let perdu = matches!(etat, Etat::Indisponible(_)) || passage.attente > ATTENTE_MAX;
        let etat = if passage.attente > ATTENTE_MAX {
            Etat::Indisponible("ne répond pas".into())
        } else {
            etat
        };
        self.noter(passage.element, &etat);

        let fini = perdu || etat == Etat::Terminee || passage.temps >= duree;
        // Une transition déjà commencée va à son terme : la couper ferait sauter l'image.
        let immediate =
            self.releve.as_ref().is_some_and(|r| r.immediate) && self.transition.is_none();
        if releve_prete && (fini || immediate) {
            self.passer_la_main(Some(passage), sources);
            return;
        }
        if perdu && self.en_manuel() {
            // La dernière image reste en place ; une caméra rebranchée reprend d'elle-même.
            self.courant = Some(passage);
            return;
        }
        if self.releve.is_some() && fini && !perdu {
            // La relève n'est pas encore prête : l'image en place reste, sans entamer la suite.
            self.courant = Some(passage);
            return;
        }
        let reste = passage
            .vue_simple()
            .and_then(|vue| sources.reste(vue))
            .map_or(duree - passage.temps, |r| r.min(duree - passage.temps));
        if fini && !perdu {
            self.retenir(&passage, sources);
        }
        if fini || reste < AVANCE {
            // Un dossier encore en cours ne prépare pas le bloc suivant du même dossier :
            // il faut d'abord savoir où celui-ci s'arrête.
            let bloque = (!fini).then(|| chemin_dossier(&self.elements[passage.element])).flatten();
            let suivant = (passage.element + 1) % self.elements.len();
            self.chercher_prochain(suivant, bloque.as_deref(), dt, sources);
        }
        if !fini {
            self.courant = Some(passage);
            return;
        }
        let depassement = if perdu { 0.0 } else { (passage.temps - duree).clamp(0.0, dt) };
        if self.prochain.is_some() {
            self.enchainer(Some(passage), depassement, sources);
        } else if perdu {
            // Plus rien à montrer : écran noir, et nouvel essai régulier.
            self.depart = (passage.element + 1) % self.elements.len();
            self.delai = DELAI_NOUVEL_ESSAI;
        } else {
            self.courant = Some(passage);
        }
    }

    /// Remplace le passage en cours par le prochain s'il est prêt ; sinon garde l'image en place.
    fn enchainer(&mut self, ancien: Option<Passage>, depassement: f64, sources: &mut impl Sources) {
        let Some(mut nouveau) = self.prochain.take() else { return };
        if self.preparer(&mut nouveau, sources) != Etat::Prete {
            self.prochain = Some(nouveau);
            self.courant = ancien;
            return;
        }
        nouveau.temps += depassement;
        if let Some(ancien) = ancien {
            let element = &self.elements[ancien.element];
            let genre = element.transition;
            let duree = element
                .duree_transition
                .unwrap_or(self.duree_transition)
                .min(self.elements[nouveau.element].duree);
            self.transition = match ancien.en_vue() {
                Some(sortante) if genre != Transition::Coupe => {
                    Some(TransitionEnCours { genre, duree, sortante, temps: depassement })
                }
                _ => None,
            };
        }
        self.courant = Some(nouveau);
    }

    /// Ouvre le premier élément disponible à partir de `depart`, en sautant les autres.
    /// S'arrête sans rien choisir s'il ne reste qu'un bloc du dossier `bloque`.
    fn chercher_prochain(
        &mut self,
        depart: usize,
        bloque: Option<&Path>,
        dt: f64,
        sources: &mut impl Sources,
    ) {
        let nombre = self.elements.len();
        self.rappeler_camera(depart, sources);
        let mut index = self.prochain.as_ref().map_or(depart, |p| p.element);
        for _ in 0..nombre {
            if bloque.is_some_and(|chemin| {
                chemin_dossier(&self.elements[index]).as_deref() == Some(chemin)
            }) {
                self.prochain = None;
                return;
            }
            let mut passage = match self.prochain.take() {
                Some(passage) => passage,
                None => self.nouveau_passage(index, 0.0),
            };
            let mut etat = self.preparer(&mut passage, sources);
            if etat == Etat::EnPreparation {
                passage.attente += dt;
                if passage.attente > ATTENTE_MAX {
                    etat = Etat::Indisponible("ne répond pas".into());
                }
            }
            self.noter(index, &etat);
            if !matches!(etat, Etat::Indisponible(_) | Etat::Terminee) {
                self.prochain = Some(passage);
                return;
            }
            index = (index + 1) % nombre;
        }
    }

    /// Une caméra revenue entre-temps reprend son tour, même si l'élément d'après était déjà prêt.
    fn rappeler_camera(&mut self, depart: usize, sources: &mut impl Sources) {
        let Some(arret) = self.prochain.as_ref().map(|p| p.element) else { return };
        let mut index = depart;
        while index != arret {
            if matches!(self.elements[index].source, Source::Camera { .. }) {
                let mut passage = self.nouveau_passage(index, 0.0);
                let etat = self.preparer(&mut passage, sources);
                if etat == Etat::Prete {
                    self.noter(index, &etat);
                    self.prochain = Some(passage);
                    return;
                }
            }
            index = (index + 1) % self.elements.len();
        }
    }

    /// Note où un dossier s'arrête s'il n'a pas tout montré, pour le bloc suivant du même dossier.
    fn retenir(&mut self, passage: &Passage, sources: &mut impl Sources) {
        let Some(chemin) = chemin_dossier(&self.elements[passage.element]) else { return };
        self.reprises.remove(&chemin);
        if let Some(arret) = passage.arret(sources)
            && arret.montres < arret.liste.len()
        {
            self.reprises.insert(chemin, Reprise { montres: 0, ..arret });
        }
    }

    /// Signale une seule fois qu'un élément est sauté, puis une fois qu'il est revenu.
    fn noter(&mut self, index: usize, etat: &Etat) {
        let element = self.elements[index].id;
        match etat {
            Etat::Indisponible(raison) => {
                if self.signales.get(&element) != Some(raison) {
                    self.signales.insert(element, raison.clone());
                    self.evenements.push(Evenement::Saute { element, raison: raison.clone() });
                }
            }
            Etat::Prete => {
                if self.signales.remove(&element).is_some() {
                    self.evenements.push(Evenement::Retabli { element });
                }
            }
            Etat::EnPreparation | Etat::Terminee => {}
        }
    }

    fn nouveau_passage(&mut self, index: usize, temps: f64) -> Passage {
        let element = self.elements[index].clone();
        let cle = nouvelle_cle();
        let simple = |contenu, depart| {
            ContenuPassage::Simple(Vue {
                id: cle,
                nom: element.source.nom(),
                contenu,
                cadrage: element.cadrage,
                depart,
                temps: 0.0,
            })
        };
        let contenu = match &element.source {
            Source::Camera { identifiant, .. } => simple(Contenu::Camera(identifiant.clone()), 0.0),
            Source::Image { chemin } => simple(Contenu::Image(chemin.clone()), 0.0),
            Source::Video { chemin } => simple(Contenu::Video(chemin.clone()), temps),
            Source::Dossier(dossier) => ContenuPassage::Dossier(Box::new(DefilementDossier {
                dossier: dossier.clone(),
                cadrage: element.cadrage,
                liste: None,
                position: 0,
                courante: None,
                suivante: None,
                decalage: temps,
                reprise: self.reprises.get(&dossier.chemin).cloned(),
                montres: 0,
            })),
        };
        Passage { element: index, cle, temps, attente: 0.0, contenu }
    }

    fn preparer(&mut self, passage: &mut Passage, sources: &mut impl Sources) -> Etat {
        let defilement = match &mut passage.contenu {
            ContenuPassage::Simple(vue) => {
                sources.preparer(vue);
                return sources.etat(vue);
            }
            ContenuPassage::Dossier(defilement) => defilement,
        };
        if defilement.liste.is_none() {
            match sources.liste(passage.cle, &defilement.dossier) {
                None => return Etat::EnPreparation,
                Some(Err(raison)) => return Etat::Indisponible(raison),
                Some(Ok(liste)) if liste.is_empty() => {
                    return Etat::Indisponible("dossier vide".into());
                }
                Some(Ok(mut liste)) => {
                    liste.retain(|fichier| defilement.dossier.fichier_actif(&fichier.nom));
                    if liste.is_empty() {
                        return Etat::Indisponible("aucun média activé dans le dossier".into());
                    }
                    defilement.position = match defilement.reprise.take() {
                        Some(reprise) => defilement.reprendre(reprise, &mut liste),
                        None => defilement.rattraper(&liste, sources),
                    };
                    defilement.liste = Some(liste);
                }
            }
        }
        let element = self.elements[passage.element].id;
        let nombre = defilement.liste.as_ref().map_or(0, Vec::len);
        for _ in 0..nombre {
            if defilement.courante.is_none() {
                let cle = nouvelle_cle();
                let decalage = std::mem::take(&mut defilement.decalage);
                defilement.courante = Some(defilement.vue(defilement.position, cle, decalage));
            }
            let vue = defilement.courante.as_ref().expect("vue créée juste au-dessus");
            sources.preparer(vue);
            match sources.etat(vue) {
                Etat::Indisponible(raison) => {
                    let fichier = defilement.nom(defilement.position);
                    if self.fichiers_signales.insert((element, fichier.clone())) {
                        self.evenements.push(Evenement::FichierIgnore { element, fichier, raison });
                    }
                    defilement.courante = None;
                    defilement.position = (defilement.position + 1) % nombre;
                }
                // Dans un dossier, la fin d'une vidéo fait passer au fichier suivant.
                Etat::Terminee => return Etat::Prete,
                etat => return etat,
            }
        }
        Etat::Indisponible("aucun fichier lisible dans le dossier".into())
    }

    /// Fait avancer la vue affichée, et passe au fichier suivant d'un dossier.
    fn defiler(&mut self, passage: &mut Passage, dt: f64, sources: &mut impl Sources) {
        let reste_element = self.elements[passage.element].duree - passage.temps;
        let element = self.elements[passage.element].id;
        let defilement = match &mut passage.contenu {
            ContenuPassage::Simple(vue) => {
                vue.temps += dt;
                return;
            }
            ContenuPassage::Dossier(defilement) => defilement,
        };
        let Some(liste) = defilement.liste.as_ref() else { return };
        let nombre = liste.len();
        let fichier = liste[defilement.position].clone();
        let Some(vue) = &mut defilement.courante else { return };
        vue.temps += dt;
        let vue = vue.clone();
        let depart = vue.depart;
        let temps = vue.temps;
        let image = matches!(vue.contenu, Contenu::Image(_));
        let etat = sources.etat(&vue);
        let reste_video = sources.reste(&vue);
        let duree = defilement.duree_affichage(&fichier, Some(&vue), sources);
        let ecoule = depart + temps;
        let fini = ecoule >= duree || etat == Etat::Terminee;
        let reste = reste_video.map_or(duree - ecoule, |r| r.min(duree - ecoule));
        let depassement = (ecoule - duree).clamp(0.0, dt);

        if nombre == 1 && image {
            return;
        }
        // Inutile d'ouvrir un fichier qui n'aura pas le temps d'être montré. La marge évite qu'un
        // arrondi le fasse apparaître une fraction de seconde à la fin de l'élément.
        if (reste >= AVANCE && !fini) || reste_element <= reste.max(RESTE_NEGLIGEABLE) {
            return;
        }
        let mut position = defilement.suivante.as_ref().map_or(defilement.position, |(p, _)| *p);
        for _ in 0..nombre {
            if defilement.suivante.is_none() {
                position = (position + 1) % nombre;
                let cle = nouvelle_cle();
                defilement.suivante = Some((position, defilement.vue(position, cle, 0.0)));
            }
            let (_, vue) = defilement.suivante.as_ref().expect("vue créée juste au-dessus");
            sources.preparer(vue);
            match sources.etat(vue) {
                Etat::Indisponible(raison) => {
                    let (position, _) = defilement.suivante.take().expect("vue présente");
                    let fichier = defilement.nom(position);
                    if self.fichiers_signales.insert((element, fichier.clone())) {
                        self.evenements.push(Evenement::FichierIgnore { element, fichier, raison });
                    }
                }
                Etat::EnPreparation => return,
                Etat::Prete | Etat::Terminee => {
                    if fini {
                        let (position, mut vue) = defilement.suivante.take().expect("vue présente");
                        vue.temps = depassement;
                        defilement.position = position;
                        defilement.montres += 1;
                        defilement.courante = Some(vue);
                    }
                    return;
                }
            }
        }
    }
}

fn chemin_dossier(element: &Element) -> Option<PathBuf> {
    match &element.source {
        Source::Dossier(dossier) => Some(dossier.chemin.clone()),
        _ => None,
    }
}

fn sources_du_dossier(elements: &[Element], chemin: &Path) -> Vec<Source> {
    elements
        .iter()
        .filter(|element| chemin_dossier(element).as_deref() == Some(chemin))
        .map(|element| element.source.clone())
        .collect()
}

/// Unique dans tout le programme : plusieurs lecteurs partagent les mêmes médias.
fn nouvelle_cle() -> u64 {
    static SUIVANTE: AtomicU64 = AtomicU64::new(1);
    SUIVANTE.fetch_add(1, Ordering::Relaxed)
}

impl DefilementDossier {
    fn vue(&self, position: usize, id: u64, depart: f64) -> Vue {
        let fichier = &self.liste.as_ref().expect("liste lue")[position];
        let contenu = match fichier.genre {
            Genre::Image => Contenu::Image(fichier.chemin.clone()),
            Genre::Video => Contenu::Video(fichier.chemin.clone()),
        };
        let (depart, temps) = match fichier.genre {
            Genre::Image => (0.0, depart),
            Genre::Video => (depart, 0.0),
        };
        Vue { id, nom: fichier.nom.clone(), contenu, cadrage: self.cadrage, depart, temps }
    }

    fn duree_affichage(&self, fichier: &Fichier, vue: Option<&Vue>, sources: &impl Sources) -> f64 {
        match self.dossier.duree_fichier(&fichier.nom) {
            Some(duree) => duree,
            None => vue
                .and_then(|vue| sources.duree(vue))
                .map(borner_duree)
                .unwrap_or_else(|| borner_duree(self.dossier.intervalle)),
        }
    }

    /// Fichier montré après `decalage` secondes ; ne garde que le temps passé dans ce fichier.
    fn rattraper(&mut self, liste: &[Fichier], sources: &impl Sources) -> usize {
        let durees: Vec<f64> =
            liste.iter().map(|fichier| self.duree_affichage(fichier, None, sources)).collect();
        let tour: f64 = durees.iter().sum();
        self.decalage %= tour.max(0.001);
        for (position, duree) in durees.into_iter().enumerate() {
            if self.decalage < duree {
                return position;
            }
            self.decalage -= duree;
        }
        0
    }

    /// Fichier par lequel continuer. Le dossier a pu changer entre-temps : si ce fichier a
    /// disparu, on prend le premier de ceux qui le suivaient.
    fn reprendre(&mut self, reprise: Reprise, liste: &mut [Fichier]) -> usize {
        self.montres = reprise.montres;
        self.decalage = 0.0;
        if self.dossier.ordre == Ordre::Aleatoire {
            // Le même tirage continue, sinon des fichiers déjà montrés reviendraient avant les
            // autres. Les nouveaux fichiers passent à la fin.
            let rang = |f: &Fichier| reprise.liste.iter().position(|a| a.nom == f.nom);
            liste.sort_by_key(|f| rang(f).unwrap_or(usize::MAX));
        }
        for (rang, attendu) in reprise.liste[reprise.position..].iter().enumerate() {
            if let Some(position) = liste.iter().position(|f| f.nom == attendu.nom) {
                self.decalage = if rang == 0 {
                    self.reprise_video(&liste[position], reprise.ecoule)
                } else {
                    0.0
                };
                return position;
            }
        }
        0
    }

    fn nom(&self, position: usize) -> String {
        self.liste.as_ref().map(|liste| liste[position].nom.clone()).unwrap_or_default()
    }

    /// Une vidéo en lecture complète repart du début ; une reprise garde l'instant d'arrêt.
    fn reprise_video(&self, fichier: &Fichier, ecoule: f64) -> f64 {
        if fichier.genre == Genre::Video
            && self.dossier.lecture_video(&fichier.nom) == LectureVideo::Complet
        {
            0.0
        } else {
            ecoule
        }
    }
}

impl Passage {
    fn vue(&self) -> Option<&Vue> {
        match &self.contenu {
            ContenuPassage::Simple(vue) => Some(vue),
            ContenuPassage::Dossier(defilement) => defilement.courante.as_ref(),
        }
    }

    /// Endroit où en est un dossier.
    fn arret(&self, sources: &mut impl Sources) -> Option<Reprise> {
        let ContenuPassage::Dossier(defilement) = &self.contenu else { return None };
        let (liste, vue) = (defilement.liste.as_ref()?, defilement.courante.as_ref()?);
        let fichier = &liste[defilement.position];
        let duree = defilement.duree_affichage(fichier, Some(vue), sources);
        let ecoule = vue.depart + vue.temps;
        let reste = sources.reste(vue).map_or(duree - ecoule, |r| r.min(duree - ecoule));
        let montre = reste <= RESTE_NEGLIGEABLE || sources.etat(vue) == Etat::Terminee;
        let (position, ecoule) = if montre {
            ((defilement.position + 1) % liste.len(), 0.0)
        } else {
            (defilement.position, ecoule)
        };
        let montres = defilement.montres + usize::from(montre);
        Some(Reprise { liste: liste.clone(), position, ecoule, montres })
    }

    fn vue_simple(&self) -> Option<&Vue> {
        match &self.contenu {
            ContenuPassage::Simple(vue) => Some(vue),
            ContenuPassage::Dossier(_) => None,
        }
    }

    fn en_vue(self) -> Option<Vue> {
        match self.contenu {
            ContenuPassage::Simple(vue) => Some(vue),
            ContenuPassage::Dossier(defilement) => defilement.courante,
        }
    }

    fn definir_cadrage(&mut self, cadrage: Cadrage) {
        match &mut self.contenu {
            ContenuPassage::Simple(vue) => vue.cadrage = cadrage,
            ContenuPassage::Dossier(defilement) => {
                defilement.cadrage = cadrage;
                defilement.suivante = None;
                if let Some(vue) = &mut defilement.courante {
                    vue.cadrage = cadrage;
                }
            }
        }
    }

    fn citer(&self, vues: &mut Vec<u64>, listes: &mut Vec<u64>) {
        match &self.contenu {
            ContenuPassage::Simple(vue) => vues.push(vue.id),
            ContenuPassage::Dossier(defilement) => {
                listes.push(self.cle);
                vues.extend(defilement.courante.iter().map(|v| v.id));
                vues.extend(defilement.suivante.iter().map(|(_, v)| v.id));
            }
        }
    }
}

#[cfg(test)]
mod tests;
