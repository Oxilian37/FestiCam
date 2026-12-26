//! Fil de diffusion. Il fait avancer la lecture, ouvre les médias, compose l'image et la présente
//! sur le projecteur, sans dépendre de l'éditeur : déplacer une fenêtre ou ouvrir un menu ne
//! ralentit pas la diffusion.

use std::collections::{BTreeSet, HashMap};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::cameras::{self, Camera, Cameras};
use crate::composition::{Cible, Cle, Compositeur, Couche, Scene};
use crate::dossier::{self, Fichier};
use crate::gpu::{Gpu, Sortie};
use crate::lecture::{Contenu, Etat, Evenement, Lecteur, Sources, Vue};
use crate::medias::{self, Image, video};
use crate::modele::{DUREE_TRANSITION_DEFAUT, Dossier, Element, Transition};

pub enum Commande {
    /// Modèle montré par l'aperçu de l'éditeur.
    Apercu(Vec<Element>),
    Lire,
    Pause,
    AllerA(usize, f64),
    Transitions(f64),
    /// Caméras déjà rencontrées.
    CamerasConnues(BTreeSet<String>),
    /// Caméras à garder ouvertes en plus de celles des modèles.
    CamerasVoulues(BTreeSet<String>),
    /// Réglages d'un téléphone relié.
    ReglerTelephone {
        id: String,
        reglage: festicam_telephones::Reglage,
    },
    /// Envoie l'application au téléphone et ouvre l'écran d'installation.
    MettreAJourTelephone(String),
    /// Taille de l'image composée.
    Taille((u32, u32)),
    /// Lance la diffusion au début du modèle, dans cette fenêtre.
    Diffuser {
        programme: u64,
        elements: Vec<Element>,
        fenetre: Box<Sortie>,
    },
    /// Prépare un autre modèle, puis le met à la place de celui diffusé.
    PasserA {
        programme: u64,
        elements: Vec<Element>,
        transition: Transition,
        immediat: bool,
    },
    AnnulerPassage,
    /// Passe en manuel : l'élément en cours reste au projecteur.
    Garder,
    /// Mode manuel : montre cette source tout de suite et la garde à l'écran.
    Montrer {
        element: Element,
        transition: Transition,
    },
    /// Fin du mode manuel : le modèle reprend à l'élément interrompu.
    Revenir(Transition),
    /// Le projecteur a disparu : la diffusion attend son retour.
    Suspendre,
    Reprendre(Box<Sortie>),
    Arreter,
    TailleProjecteur(u32, u32),
    Quitter,
}

/// Image que l'éditeur peut afficher. `version` change quand la texture est remplacée.
#[derive(Clone)]
pub struct Apercu {
    pub vue: wgpu::TextureView,
    pub taille: (u32, u32),
    pub version: u64,
}

/// Lecture d'un modèle, telle que l'éditeur la montre.
#[derive(Clone)]
pub struct EtatCanal {
    pub programme: u64,
    pub en_marche: bool,
    /// Mode manuel : la source montrée reste jusqu'au prochain choix.
    pub manuel: bool,
    /// Rang de l'élément montré, et position dans le modèle en secondes.
    pub position: Option<(usize, f64)>,
    pub a_l_ecran: Option<String>,
    pub image: Apercu,
}

/// État publié par le fil de diffusion et lu par l'éditeur.
#[derive(Clone, Default)]
pub struct Publication {
    pub apercu: Option<EtatCanal>,
    /// Présent tant que la diffusion est lancée, même sans projecteur.
    pub antenne: Option<EtatCanal>,
    pub cameras: Vec<Camera>,
    pub recherche_faite: bool,
    pub etats: HashMap<String, cameras::Etat>,
    pub images_cameras: HashMap<String, Apercu>,
    /// Téléphones branchés, reliés ou non.
    pub telephones: Vec<festicam_telephones::Telephone>,
    /// Ce qui empêche `adb` de fonctionner.
    pub probleme_telephones: Option<String>,
    /// Dernier message d'une mise à jour de téléphone.
    pub avis_telephone: Option<String>,
    pub evenements: Vec<Evenement>,
    /// Images présentées sur le projecteur depuis le début de la diffusion.
    pub images_projetees: u64,
}

pub struct Moteur {
    commandes: Sender<Commande>,
    publication: Arc<Mutex<Publication>>,
    /// Fenêtres rendues par le fil : elles doivent être fermées dans le fil principal.
    pub rendues: Receiver<Box<Sortie>>,
    fil: Option<std::thread::JoinHandle<()>>,
}

impl Moteur {
    pub fn demarrer(gpu: Gpu) -> Self {
        let (commandes, reception) = channel();
        let (envoi, rendues) = channel();
        let publication = Arc::new(Mutex::new(Publication::default()));
        let partage = publication.clone();
        let fil = std::thread::Builder::new()
            .name("diffusion".into())
            .spawn(move || Fil::nouveau(gpu, partage, envoi).tourner(&reception))
            .expect("création du fil de diffusion");
        Self { commandes, publication, rendues, fil: Some(fil) }
    }

    pub fn envoyer(&self, commande: Commande) {
        let _ = self.commandes.send(commande);
    }

    /// État actuel ; les événements ne sont remis qu'une fois.
    pub fn publication(&self) -> Publication {
        let mut partage = self.publication.lock().unwrap();
        let copie = partage.clone();
        partage.evenements.clear();
        copie
    }
}

impl Drop for Moteur {
    fn drop(&mut self) {
        self.envoyer(Commande::Quitter);
        if let Some(fil) = self.fil.take() {
            let _ = fil.join();
        }
    }
}

/// Une lecture et son image. L'éditeur et le projecteur ont chacun la leur : on peut préparer un
/// modèle pendant qu'un autre est diffusé.
struct Canal {
    lecteur: Lecteur,
    medias: Medias,
    cible: Cible,
    version: u64,
    scene: Option<Scene>,
}

impl Canal {
    fn etat(&self) -> EtatCanal {
        EtatCanal {
            programme: self.lecteur.programme(),
            en_marche: self.lecteur.en_marche(),
            manuel: self.lecteur.en_manuel(),
            position: self.lecteur.position(),
            a_l_ecran: self.lecteur.composition().principale.map(|vue| vue.nom.clone()),
            image: Apercu {
                vue: self.cible.vue.clone(),
                taille: self.cible.taille,
                version: self.version,
            },
        }
    }
}

/// Ce que les deux lectures partagent.
struct Commun {
    taille: (u32, u32),
    duree_transition: f64,
    cameras: Cameras,
    cameras_voulues: BTreeSet<String>,
}

struct Fil {
    commun: Commun,
    compositeur: Compositeur,
    apercu: Canal,
    antenne: Option<Canal>,
    cameras_supplementaires: BTreeSet<String>,
    projecteur: Option<Box<Sortie>>,
    publication: Arc<Mutex<Publication>>,
    rendre: Sender<Box<Sortie>>,
    versions_cameras: HashMap<String, (wgpu::TextureView, u64)>,
    version: u64,
    images_projetees: u64,
    avis_telephone: Arc<Mutex<Option<String>>>,
}

impl Fil {
    fn nouveau(
        gpu: Gpu,
        publication: Arc<Mutex<Publication>>,
        rendre: Sender<Box<Sortie>>,
    ) -> Self {
        let compositeur = Compositeur::nouveau(gpu);
        let taille = (1920, 1080);
        Self {
            commun: Commun {
                taille,
                duree_transition: DUREE_TRANSITION_DEFAUT,
                cameras: Cameras::nouvelles(),
                cameras_voulues: BTreeSet::new(),
            },
            apercu: Canal {
                lecteur: Lecteur::default(),
                medias: Medias::default(),
                cible: compositeur.cible(taille),
                version: 0,
                scene: None,
            },
            compositeur,
            antenne: None,
            cameras_supplementaires: BTreeSet::new(),
            projecteur: None,
            publication,
            rendre,
            versions_cameras: HashMap::new(),
            version: 0,
            images_projetees: 0,
            avis_telephone: Arc::new(Mutex::new(None)),
        }
    }

    fn tourner(mut self, commandes: &Receiver<Commande>) {
        let mut dernier = Instant::now();
        loop {
            let debut = Instant::now();
            loop {
                match commandes.try_recv() {
                    Ok(Commande::Quitter) | Err(TryRecvError::Disconnected) => {
                        self.rendre_projecteur();
                        return;
                    }
                    Ok(commande) => self.executer(commande),
                    Err(TryRecvError::Empty) => break,
                }
            }
            let ecoule = debut.duration_since(dernier).as_secs_f64();
            dernier = debut;
            // Après une mise en veille, la lecture reprend où elle en était.
            self.avancer(if ecoule > 2.0 { 0.0 } else { ecoule });

            let presentee = match (&self.projecteur, &self.antenne) {
                (Some(fenetre), Some(antenne)) => {
                    self.compositeur.projeter(&antenne.cible, fenetre)
                }
                _ => false,
            };
            self.images_projetees += u64::from(presentee);
            self.publier();
            // L'écran du projecteur donne le rythme ; sinon, environ 60 images par seconde.
            let attente = if presentee { 4 } else { 16 };
            std::thread::sleep(Duration::from_millis(attente).saturating_sub(debut.elapsed()));
        }
    }

    fn rendre_projecteur(&mut self) {
        if let Some(sortie) = self.projecteur.take() {
            let _ = self.rendre.send(sortie);
        }
    }

    fn nouvelle_version(&mut self) -> u64 {
        self.version += 1;
        self.version
    }

    fn executer(&mut self, commande: Commande) {
        match commande {
            Commande::Apercu(elements) => self.apercu.lecteur.definir(elements),
            Commande::Lire => self.apercu.lecteur.demarrer(),
            Commande::Pause => self.apercu.lecteur.mettre_en_pause(),
            Commande::AllerA(index, temps) => self.apercu.lecteur.aller_a(index, temps),
            Commande::Transitions(duree) => {
                self.commun.duree_transition = duree;
                self.apercu.lecteur.definir_duree_transition(duree);
                if let Some(antenne) = &mut self.antenne {
                    antenne.lecteur.definir_duree_transition(duree);
                }
            }
            Commande::CamerasConnues(ids) => self.commun.cameras.definir_connues(ids),
            Commande::CamerasVoulues(ids) => self.cameras_supplementaires = ids,
            Commande::ReglerTelephone { id, reglage } => {
                let _ = self.commun.cameras.telephones.regler(&id, reglage);
            }
            Commande::MettreAJourTelephone(id) => {
                *self.avis_telephone.lock().unwrap() = Some("Envoi de la mise à jour…".into());
                let telephones = self.commun.cameras.telephones.clone();
                let avis = self.avis_telephone.clone();
                std::thread::spawn(move || {
                    let texte = match telephones.mettre_a_jour(&id) {
                        Ok(()) => "Confirmez l'installation sur le téléphone.".into(),
                        Err(erreur) => erreur.to_string(),
                    };
                    *avis.lock().unwrap() = Some(texte);
                });
            }
            Commande::Taille(taille) => {
                self.commun.taille = taille;
                let versions = (self.nouvelle_version(), self.nouvelle_version());
                let canaux = std::iter::once((&mut self.apercu, versions.0))
                    .chain(self.antenne.iter_mut().map(|canal| (canal, versions.1)));
                for (canal, version) in canaux.filter(|(c, _)| c.cible.taille != taille) {
                    canal.cible = self.compositeur.cible(taille);
                    canal.version = version;
                    canal.scene = None;
                }
            }
            Commande::Diffuser { programme, elements, fenetre } => {
                self.rendre_projecteur();
                self.projecteur = Some(fenetre);
                self.images_projetees = 0;
                let mut lecteur = Lecteur::default();
                lecteur.definir_programme(programme);
                lecteur.definir_duree_transition(self.commun.duree_transition);
                lecteur.definir(elements);
                lecteur.demarrer_du_debut();
                self.antenne = Some(Canal {
                    lecteur,
                    medias: Medias::default(),
                    cible: self.compositeur.cible(self.commun.taille),
                    version: self.nouvelle_version(),
                    scene: None,
                });
            }
            Commande::PasserA { programme, elements, transition, immediat } => {
                if let Some(antenne) = &mut self.antenne {
                    antenne.lecteur.preparer_releve(programme, elements, transition, immediat);
                }
            }
            Commande::AnnulerPassage => {
                if let Some(antenne) = &mut self.antenne {
                    antenne.lecteur.annuler_releve();
                }
            }
            Commande::Garder => {
                if let Some(antenne) = &mut self.antenne {
                    antenne.lecteur.garder();
                }
            }
            Commande::Montrer { element, transition } => {
                if let Some(antenne) = &mut self.antenne {
                    antenne.lecteur.montrer(element, transition);
                }
            }
            Commande::Revenir(transition) => {
                if let Some(antenne) = &mut self.antenne {
                    antenne.lecteur.revenir(transition);
                }
            }
            Commande::Suspendre => {
                if let Some(antenne) = &mut self.antenne {
                    antenne.lecteur.mettre_en_pause();
                }
                self.rendre_projecteur();
            }
            Commande::Reprendre(fenetre) => {
                self.rendre_projecteur();
                if let Some(antenne) = &mut self.antenne {
                    antenne.lecteur.demarrer();
                    self.projecteur = Some(fenetre);
                } else {
                    let _ = self.rendre.send(fenetre);
                }
            }
            Commande::Arreter => {
                self.antenne = None;
                self.rendre_projecteur();
            }
            Commande::TailleProjecteur(largeur, hauteur) => {
                if let Some(projecteur) = &mut self.projecteur {
                    projecteur.redimensionner(self.compositeur.gpu(), largeur, hauteur);
                }
            }
            Commande::Quitter => unreachable!("traitée par la boucle"),
        }
    }

    fn avancer(&mut self, ecoule: f64) {
        let commun = &mut self.commun;
        commun.cameras_voulues.clone_from(&self.cameras_supplementaires);
        for canal in std::iter::once(&mut self.apercu).chain(&mut self.antenne) {
            canal.lecteur.avancer(ecoule, &mut Acces { medias: &mut canal.medias, commun });
        }
        commun.cameras.entretenir(&commun.cameras_voulues);
        let mut fraiches = Vec::new();
        for (id, image) in commun.cameras.images() {
            let cle = Cle::Camera(id);
            self.compositeur.charger(&cle, &image);
            fraiches.push(cle);
        }

        for canal in std::iter::once(&mut self.apercu).chain(&mut self.antenne) {
            composer(canal, &mut self.compositeur, &mut fraiches);
        }

        let canaux = || std::iter::once(&self.apercu).chain(&self.antenne);
        let ouvertes: Vec<u64> = canaux().flat_map(|c| c.medias.ouverts.keys().copied()).collect();
        // La dernière image d'une caméra perdue reste le temps qu'elle soit remplacée.
        let montrees: Vec<Cle> = canaux()
            .filter_map(|c| c.scene.as_ref())
            .flat_map(|s| s.principale.iter().chain(s.sortante.iter().map(|(couche, _, _)| couche)))
            .map(|couche| couche.cle.clone())
            .collect();
        self.compositeur.conserver(|cle| match cle {
            Cle::Vue(id) => ouvertes.contains(id),
            Cle::Camera(id) => commun.cameras_voulues.contains(id) || montrees.contains(cle),
        });
    }

    fn publier(&mut self) {
        let cameras = self.commun.cameras.presentes();
        let mut images_cameras = HashMap::new();
        for id in cameras.iter().map(|c| &c.id) {
            let Some((vue, taille)) = self.compositeur.toile(&Cle::Camera(id.clone())) else {
                continue;
            };
            let version = match self.versions_cameras.get(id) {
                Some((connue, version)) if connue == vue => *version,
                _ => {
                    self.version += 1;
                    self.versions_cameras.insert(id.clone(), (vue.clone(), self.version));
                    self.version
                }
            };
            images_cameras.insert(id.clone(), Apercu { vue: vue.clone(), taille, version });
        }
        self.versions_cameras.retain(|id, _| images_cameras.contains_key(id));
        let etats =
            cameras.iter().map(|c| (c.id.clone(), self.commun.cameras.etat(&c.id))).collect();
        let mut evenements = self.apercu.lecteur.evenements();
        evenements.extend(self.antenne.iter_mut().flat_map(|canal| canal.lecteur.evenements()));

        let mut publication = self.publication.lock().unwrap();
        publication.apercu = Some(self.apercu.etat());
        publication.antenne = self.antenne.as_ref().map(Canal::etat);
        publication.evenements.extend(evenements);
        publication.recherche_faite = self.commun.cameras.recherche_faite();
        publication.cameras = cameras;
        publication.etats = etats;
        publication.images_cameras = images_cameras;
        publication.images_projetees = self.images_projetees;
        publication.telephones = self.commun.cameras.telephones.liste();
        publication.probleme_telephones = self.commun.cameras.telephones.probleme();
        publication.avis_telephone = self.avis_telephone.lock().unwrap().clone();
    }
}

/// Envoie les nouvelles images d'une lecture à la carte graphique et compose le résultat.
fn composer(canal: &mut Canal, compositeur: &mut Compositeur, fraiches: &mut Vec<Cle>) {
    let composition = canal.lecteur.composition();
    let sortante = composition.sortante.map(|(vue, _, _)| vue);
    for vue in composition.principale.into_iter().chain(sortante) {
        if let Some(image) = canal.medias.image(vue) {
            compositeur.charger(&Cle::Vue(vue.id), &image);
            canal.medias.recycler(vue, image);
            fraiches.push(Cle::Vue(vue.id));
        }
    }
    let couche = |vue: &Vue| Couche {
        cle: match &vue.contenu {
            Contenu::Camera(id) => Cle::Camera(id.clone()),
            _ => Cle::Vue(vue.id),
        },
        cadrage: vue.cadrage,
    };
    let scene = Scene {
        principale: composition.principale.map(couche),
        sortante: composition.sortante.map(|(vue, genre, t)| (couche(vue), genre, t as f32)),
    };
    let changee = scene
        .principale
        .iter()
        .chain(scene.sortante.iter().map(|(couche, _, _)| couche))
        .any(|couche| fraiches.contains(&couche.cle));
    if changee || canal.scene.as_ref() != Some(&scene) {
        compositeur.composer(&canal.cible, &scene);
        canal.scene = Some(scene);
    }
}

/// Résultat attendu d'un fil de lecture.
type Attendu<T> = Arc<Mutex<Option<T>>>;

fn en_arriere_plan<T: Send + 'static>(travail: impl FnOnce() -> T + Send + 'static) -> Attendu<T> {
    let attendu = Arc::new(Mutex::new(None));
    let faible = Arc::downgrade(&attendu);
    std::thread::spawn(move || {
        if faible.strong_count() == 0 {
            return;
        }
        let resultat = travail();
        if let Some(attendu) = faible.upgrade() {
            *attendu.lock().unwrap() = Some(resultat);
        }
    });
    attendu
}

enum Ouvert {
    Camera,
    Image { attendue: Attendu<Result<Image, String>>, montree: bool },
    Video(video::Lecture),
}

/// Fichiers ouverts par une lecture.
#[derive(Default)]
struct Medias {
    ouverts: HashMap<u64, Ouvert>,
    listes: HashMap<u64, Attendu<Result<Vec<Fichier>, String>>>,
}

impl Medias {
    /// Nouvelle image d'une vue, s'il y en a une.
    fn image(&mut self, vue: &Vue) -> Option<Image> {
        match self.ouverts.get_mut(&vue.id)? {
            Ouvert::Camera => None,
            Ouvert::Video(lecture) => lecture.image(vue.temps),
            Ouvert::Image { attendue, montree } => {
                if *montree {
                    return None;
                }
                let image = match attendue.lock().unwrap().as_mut()? {
                    Ok(image) => {
                        // La mémoire est rendue ; la copie reste dans la carte graphique.
                        let octets = std::mem::take(&mut image.octets);
                        Image { octets, ..*image }
                    }
                    Err(_) => return None,
                };
                *montree = true;
                Some(image)
            }
        }
    }

    fn recycler(&self, vue: &Vue, image: Image) {
        if let Some(Ouvert::Video(lecture)) = self.ouverts.get(&vue.id) {
            lecture.recycler(image);
        }
    }
}

/// Les vrais médias, tels que le moteur de lecture les demande.
struct Acces<'a> {
    medias: &'a mut Medias,
    commun: &'a mut Commun,
}

impl Sources for Acces<'_> {
    fn preparer(&mut self, vue: &Vue) {
        if let Contenu::Camera(id) = &vue.contenu {
            self.commun.cameras_voulues.insert(id.clone());
        }
        let (taille, cadrage) = (self.commun.taille, vue.cadrage);
        self.medias.ouverts.entry(vue.id).or_insert_with(|| match &vue.contenu {
            Contenu::Camera(_) => Ouvert::Camera,
            Contenu::Image(chemin) => {
                let chemin: PathBuf = chemin.clone();
                let attendue = en_arriere_plan(move || {
                    medias::image::lire(&chemin, taille, cadrage).map_err(|e| e.to_string())
                });
                Ouvert::Image { attendue, montree: false }
            }
            Contenu::Video(chemin) => {
                Ouvert::Video(video::Lecture::ouvrir(chemin.clone(), vue.depart, taille, cadrage))
            }
        });
    }

    fn etat(&mut self, vue: &Vue) -> Etat {
        match (&vue.contenu, self.medias.ouverts.get(&vue.id)) {
            (Contenu::Camera(id), _) => match self.commun.cameras.etat(id) {
                cameras::Etat::Active => Etat::Prete,
                cameras::Etat::Ouverture => Etat::EnPreparation,
                cameras::Etat::Indisponible(raison) => Etat::Indisponible(raison),
            },
            (_, Some(Ouvert::Image { attendue, .. })) => match &*attendue.lock().unwrap() {
                None => Etat::EnPreparation,
                Some(Ok(_)) => Etat::Prete,
                Some(Err(raison)) => Etat::Indisponible(raison.clone()),
            },
            (_, Some(Ouvert::Video(lecture))) => match lecture.etat(vue.temps) {
                video::Etat::EnPreparation => Etat::EnPreparation,
                video::Etat::Prete => Etat::Prete,
                video::Etat::Terminee => Etat::Terminee,
                video::Etat::Illisible(raison) => Etat::Indisponible(raison),
            },
            (_, Some(Ouvert::Camera) | None) => Etat::EnPreparation,
        }
    }

    fn reste(&self, vue: &Vue) -> Option<f64> {
        let Some(Ouvert::Video(lecture)) = self.medias.ouverts.get(&vue.id) else { return None };
        Some(lecture.infos()?.duree? - vue.depart - vue.temps)
    }

    fn liste(&mut self, cle: u64, dossier: &Dossier) -> Option<Result<Vec<Fichier>, String>> {
        let attendue = self.medias.listes.entry(cle).or_insert_with(|| {
            let (chemin, ordre) = (dossier.chemin.clone(), dossier.ordre);
            en_arriere_plan(move || {
                dossier::lister(&chemin, ordre).map_err(|_| "dossier introuvable".to_string())
            })
        });
        attendue.lock().unwrap().clone()
    }

    fn conserver(&mut self, vues: &[u64], listes: &[u64]) {
        self.medias.ouverts.retain(|id, _| vues.contains(id));
        self.medias.listes.retain(|cle, _| listes.contains(cle));
    }
}
