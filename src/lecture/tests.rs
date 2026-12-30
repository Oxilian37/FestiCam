use std::collections::{BTreeMap, HashMap, HashSet};
use std::time::SystemTime;

use super::*;
use crate::modele::{Ordre, ReglageFichier};

const PAS: f64 = 1.0 / 60.0;

/// Médias simulés : tout est disponible sauf ce qui est cité dans `pannes`.
#[derive(Default)]
struct Simulation {
    pannes: HashSet<String>,
    durees_video: HashMap<String, f64>,
    dossiers: HashMap<String, Vec<&'static str>>,
    /// Secondes nécessaires pour ouvrir un média.
    lenteur: f64,
    ouverts: HashMap<u64, f64>,
    temps: f64,
    lectures_dossier: HashSet<u64>,
}

fn cle(contenu: &Contenu) -> String {
    match contenu {
        Contenu::Camera(id) => id.clone(),
        Contenu::Image(chemin) | Contenu::Video(chemin) => {
            chemin.file_name().unwrap().to_string_lossy().into_owned()
        }
    }
}

impl Sources for Simulation {
    fn preparer(&mut self, vue: &Vue) {
        let temps = self.temps;
        self.ouverts.entry(vue.id).or_insert(temps);
    }

    fn etat(&mut self, vue: &Vue) -> Etat {
        let nom = cle(&vue.contenu);
        if self.pannes.contains(&nom) {
            return Etat::Indisponible("absent".into());
        }
        if self.temps - self.ouverts[&vue.id] < self.lenteur {
            return Etat::EnPreparation;
        }
        match self.durees_video.get(&nom) {
            Some(duree) if vue.depart + vue.temps >= *duree => Etat::Terminee,
            _ => Etat::Prete,
        }
    }

    fn reste(&self, vue: &Vue) -> Option<f64> {
        let duree = self.durees_video.get(&cle(&vue.contenu))?;
        Some(duree - vue.depart - vue.temps)
    }

    fn liste(&mut self, cle: u64, dossier: &Dossier) -> Option<Result<Vec<Fichier>, String>> {
        self.lectures_dossier.insert(cle);
        let nom = dossier.chemin.to_string_lossy();
        Some(match self.dossiers.get(nom.as_ref()) {
            None => Err("dossier introuvable".into()),
            Some(noms) => Ok(noms
                .iter()
                .map(|nom| Fichier {
                    chemin: nom.into(),
                    nom: nom.to_string(),
                    genre: crate::dossier::genre(nom.as_ref()).unwrap(),
                    date: SystemTime::UNIX_EPOCH,
                })
                .collect()),
        })
    }

    fn conserver(&mut self, vues: &[u64], _listes: &[u64]) {
        self.ouverts.retain(|id, _| vues.contains(id));
        assert!(self.ouverts.len() <= 5, "médias non refermés : {}", self.ouverts.len());
    }
}

fn camera(id: &str, duree: f64) -> Element {
    element(Source::Camera { identifiant: id.into(), nom: id.into() }, duree)
}

fn image(nom: &str, duree: f64) -> Element {
    element(Source::Image { chemin: nom.into() }, duree)
}

fn video(nom: &str, duree: f64) -> Element {
    element(Source::Video { chemin: nom.into() }, duree)
}

fn dossier(nom: &str, intervalle: f64, duree: f64) -> Element {
    let dossier = Dossier {
        chemin: nom.into(),
        intervalle,
        ordre: Ordre::Nom,
        lecture_video: Default::default(),
        fichiers: BTreeMap::new(),
    };
    element(Source::Dossier(dossier), duree)
}

fn element(source: Source, duree: f64) -> Element {
    Element { duree, ..Element::nouveau(source, Transition::Coupe) }
}

struct Banc {
    lecteur: Lecteur,
    monde: Simulation,
}

impl Banc {
    fn nouveau(elements: Vec<Element>) -> Self {
        let mut lecteur = Lecteur::default();
        lecteur.definir(elements);
        lecteur.demarrer_du_debut();
        Self { lecteur, monde: Simulation::default() }
    }

    fn a_l_ecran(&self) -> String {
        self.lecteur.composition().principale.map_or("noir".into(), |v| cle(&v.contenu))
    }

    fn pas(&mut self) {
        self.monde.temps += PAS;
        self.lecteur.avancer(PAS, &mut self.monde);
    }

    /// Fait tourner l'horloge et renvoie ce qui a été montré, avec sa durée arrondie au dixième.
    fn derouler(&mut self, secondes: f64) -> Vec<(String, f64)> {
        let mut vu: Vec<(String, f64)> = Vec::new();
        for _ in 0..(secondes / PAS).round() as usize {
            self.pas();
            let nom = self.a_l_ecran();
            match vu.last_mut() {
                Some((dernier, duree)) if *dernier == nom => *duree += PAS,
                _ => vu.push((nom, PAS)),
            }
        }
        for (_, duree) in &mut vu {
            *duree = (*duree * 10.0).round() / 10.0;
        }
        vu
    }

    fn noms(&mut self, secondes: f64) -> Vec<String> {
        self.derouler(secondes).into_iter().map(|(nom, _)| nom).collect()
    }
}

fn suite(attendu: &[(&str, f64)]) -> Vec<(String, f64)> {
    attendu.iter().map(|(nom, duree)| (nom.to_string(), *duree)).collect()
}

#[test]
fn elements_dans_l_ordre_puis_boucle_au_debut() {
    let mut banc = Banc::nouveau(vec![camera("cam1", 10.0), image("a.png", 4.0)]);
    let vu = banc.derouler(27.9);
    assert_eq!(vu, suite(&[("cam1", 10.0), ("a.png", 4.0), ("cam1", 10.0), ("a.png", 3.9)]));
}

#[test]
fn horloge_sans_derive_apres_de_nombreuses_boucles() {
    let mut banc = Banc::nouveau(vec![image("a.png", 1.01), image("b.png", 1.02)]);
    banc.derouler(203.0 - 0.1);
    assert_eq!(banc.a_l_ecran(), "b.png");
    banc.derouler(0.2);
    assert_eq!(banc.a_l_ecran(), "a.png");
}

#[test]
fn un_seul_element_tourne_en_boucle() {
    let mut banc = Banc::nouveau(vec![video("v.mp4", 30.0)]);
    banc.monde.durees_video.insert("v.mp4".into(), 5.0);
    assert_eq!(banc.derouler(17.0), suite(&[("v.mp4", 17.0)]));
    let vue = banc.lecteur.composition().principale.unwrap().clone();
    assert!((vue.temps - 2.0).abs() < 0.2, "la vidéo a recommencé : {}", vue.temps);
}

#[test]
fn video_plus_courte_passe_au_suivant_et_plus_longue_est_coupee() {
    let mut banc = Banc::nouveau(vec![
        video("courte.mp4", 10.0),
        video("longue.mp4", 6.0),
        image("a.png", 2.0),
    ]);
    banc.monde.durees_video.insert("courte.mp4".into(), 4.0);
    banc.monde.durees_video.insert("longue.mp4".into(), 60.0);
    let vu = banc.derouler(11.8);
    assert_eq!(vu, suite(&[("courte.mp4", 4.0), ("longue.mp4", 6.0), ("a.png", 1.7)]));
}

#[test]
fn dossier_defile_selon_l_intervalle_et_les_reglages_individuels() {
    let mut element = dossier("d", 3.0, 10.0);
    let Source::Dossier(reglages) = &mut element.source else { unreachable!() };
    reglages
        .fichiers
        .insert("b.png".into(), ReglageFichier { duree: Some(5.0), ..Default::default() });
    let mut banc = Banc::nouveau(vec![element, image("fin.png", 2.0)]);
    banc.monde.dossiers.insert("d".into(), vec!["a.png", "b.png", "c.png"]);
    let vu = banc.derouler(11.9);
    assert_eq!(vu, suite(&[("a.png", 3.0), ("b.png", 5.0), ("c.png", 2.0), ("fin.png", 1.9)]));
}

#[test]
fn dossier_plus_court_que_sa_duree_recommence() {
    let mut banc = Banc::nouveau(vec![dossier("d", 2.0, 9.0), image("fin.png", 1.0)]);
    banc.monde.dossiers.insert("d".into(), vec!["a.png", "b.png"]);
    let vu = banc.noms(9.5);
    assert_eq!(vu, ["a.png", "b.png", "a.png", "b.png", "a.png", "fin.png"]);
}

#[test]
fn dernier_fichier_sans_eclair_quand_l_intervalle_tombe_juste() {
    let mut banc = Banc::nouveau(vec![dossier("d", 3.0, 9.0), image("fin.png", 1.0)]);
    banc.monde.dossiers.insert("d".into(), vec!["a.png", "b.png", "c.png", "d.png"]);
    assert_eq!(banc.noms(9.5), ["a.png", "b.png", "c.png", "fin.png"]);
}

#[test]
fn video_de_dossier_suit_les_memes_regles() {
    let mut banc = Banc::nouveau(vec![dossier("d", 4.0, 12.0)]);
    banc.monde.dossiers.insert("d".into(), vec!["courte.mp4", "longue.mp4", "z.png"]);
    banc.monde.durees_video.insert("courte.mp4".into(), 2.0);
    banc.monde.durees_video.insert("longue.mp4".into(), 60.0);
    let vu = banc.derouler(9.9);
    assert_eq!(vu, suite(&[("courte.mp4", 2.0), ("longue.mp4", 4.0), ("z.png", 3.9)]));
}

#[test]
fn dossier_relu_a_chaque_passage() {
    let mut banc = Banc::nouveau(vec![dossier("d", 1.0, 2.0), image("fin.png", 4.0)]);
    banc.monde.dossiers.insert("d".into(), vec!["a.png"]);
    assert_eq!(banc.noms(3.0), ["a.png", "fin.png"]);
    banc.monde.dossiers.insert("d".into(), vec!["a.png", "b.png"]);
    assert_eq!(banc.noms(5.0), ["fin.png", "a.png", "b.png"]);
}

#[test]
fn dossier_vide_et_fichier_manquant_sautes_avec_un_seul_message() {
    let elements = vec![image("a.png", 2.0), dossier("vide", 3.0, 10.0), image("perdue.png", 5.0)];
    let (vide, perdue) = (elements[1].id, elements[2].id);
    let mut banc = Banc::nouveau(elements);
    banc.monde.dossiers.insert("vide".into(), vec![]);
    banc.monde.pannes.insert("perdue.png".into());
    assert_eq!(banc.derouler(20.0), suite(&[("a.png", 20.0)]));
    assert_eq!(
        banc.lecteur.evenements(),
        [
            Evenement::Saute { element: vide, raison: "dossier vide".into() },
            Evenement::Saute { element: perdue, raison: "absent".into() },
        ]
    );
}

#[test]
fn fichier_illisible_d_un_dossier_saute() {
    let mut banc = Banc::nouveau(vec![dossier("d", 2.0, 6.0)]);
    banc.monde.dossiers.insert("d".into(), vec!["casse.png", "a.png", "casse2.png", "b.png"]);
    banc.monde.pannes.extend(["casse.png".into(), "casse2.png".into()]);
    assert_eq!(banc.noms(5.5), ["a.png", "b.png", "a.png"]);
    let ignores = banc.lecteur.evenements();
    assert_eq!(ignores.len(), 2, "{ignores:?}");
}

#[test]
fn dossier_dont_aucun_fichier_n_est_lisible() {
    let mut banc = Banc::nouveau(vec![dossier("d", 2.0, 6.0), image("a.png", 3.0)]);
    banc.monde.dossiers.insert("d".into(), vec!["x.png", "y.png"]);
    banc.monde.pannes.extend(["x.png".into(), "y.png".into()]);
    assert_eq!(banc.noms(5.0), ["a.png"]);
}

#[test]
fn camera_debranchee_puis_rebranchee() {
    let elements = vec![camera("cam1", 10.0), image("a.png", 5.0)];
    let cam = elements[0].id;
    let mut banc = Banc::nouveau(elements);
    banc.derouler(3.0);
    assert_eq!(banc.a_l_ecran(), "cam1");

    banc.monde.pannes.insert("cam1".into());
    banc.derouler(0.1);
    assert_eq!(banc.a_l_ecran(), "a.png", "passage immédiat à l'élément suivant");
    assert_eq!(
        banc.lecteur.evenements(),
        [Evenement::Saute { element: cam, raison: "absent".into() }]
    );
    assert_eq!(banc.noms(12.0), ["a.png"], "la caméra reste sautée tant qu'elle est absente");
    assert!(banc.lecteur.evenements().is_empty());

    banc.monde.pannes.clear();
    let vu = banc.noms(5.0);
    assert_eq!(vu, ["a.png", "cam1"], "la caméra reprend sa place");
    assert_eq!(banc.lecteur.evenements(), [Evenement::Retabli { element: cam }]);
}

#[test]
fn seule_camera_debranchee_ecran_noir_puis_reprise() {
    let mut banc = Banc::nouveau(vec![camera("cam1", 10.0)]);
    banc.derouler(2.0);
    banc.monde.pannes.insert("cam1".into());
    banc.derouler(0.1);
    assert_eq!(banc.a_l_ecran(), "noir");
    banc.derouler(30.0);
    assert_eq!(banc.a_l_ecran(), "noir");
    banc.monde.pannes.clear();
    banc.derouler(1.0);
    assert_eq!(banc.a_l_ecran(), "cam1");
}

#[test]
fn deux_cameras_dont_une_absente() {
    let mut banc =
        Banc::nouveau(vec![camera("cam1", 2.0), camera("cam2", 2.0), camera("cam3", 2.0)]);
    banc.monde.pannes.insert("cam2".into());
    assert_eq!(banc.noms(7.0), ["cam1", "cam3", "cam1", "cam3"]);
}

#[test]
fn media_lent_l_image_precedente_reste_affichee() {
    let mut banc = Banc::nouveau(vec![image("a.png", 2.0), image("b.png", 5.0)]);
    banc.monde.lenteur = 4.0;
    let vu = banc.derouler(20.0);
    assert_eq!(vu[0].0, "noir");
    // Ouvert dès le début de « a », « b » est prêt au bout de 4 secondes.
    assert_eq!(vu[1], ("a.png".into(), 4.0));
    assert_eq!(vu[2], ("b.png".into(), 6.0));
}

#[test]
fn media_qui_ne_repond_pas_est_saute() {
    let mut banc = Banc::nouveau(vec![image("a.png", 2.0)]);
    banc.derouler(1.0);
    banc.monde.lenteur = 1000.0;
    banc.lecteur.definir(vec![image("b.png", 2.0)]);
    banc.derouler(10.0);
    let evenements = banc.lecteur.evenements();
    assert!(
        matches!(&evenements[0], Evenement::Saute { raison, .. } if raison == "ne répond pas"),
        "{evenements:?}"
    );
}

#[test]
fn transition_au_debut_de_l_element_suivant_sans_allonger_le_modele() {
    let mut premier = image("a.png", 5.0);
    premier.transition = Transition::Balayage;
    let mut second = image("b.png", 5.0);
    second.transition = Transition::FonduNoir;
    let mut banc = Banc::nouveau(vec![premier, second]);
    banc.derouler(4.5);
    assert!(banc.lecteur.composition().sortante.is_none(), "pas de transition au démarrage");

    banc.derouler(1.0);
    let composition = banc.lecteur.composition();
    let (sortante, genre, avancement) = composition.sortante.unwrap();
    assert_eq!((cle(&sortante.contenu).as_str(), genre), ("a.png", Transition::Balayage));
    assert!((avancement - 0.5).abs() < 0.05, "{avancement}");
    assert_eq!(banc.a_l_ecran(), "b.png");

    banc.derouler(1.0);
    assert!(banc.lecteur.composition().sortante.is_none());

    // La transition du dernier élément relie la fin de la boucle à son début.
    banc.derouler(4.0);
    let composition = banc.lecteur.composition();
    assert_eq!(composition.sortante.unwrap().1, Transition::FonduNoir);
    assert_eq!(cle(&composition.principale.unwrap().contenu), "a.png");
}

#[test]
fn coupe_sans_transition() {
    let mut banc = Banc::nouveau(vec![image("a.png", 1.0), image("b.png", 1.0)]);
    for _ in 0..300 {
        banc.pas();
        assert!(banc.lecteur.composition().sortante.is_none());
    }
}

#[test]
fn position_dans_le_modele() {
    let mut banc = Banc::nouveau(vec![image("a.png", 4.0), image("b.png", 6.0)]);
    banc.derouler(5.5);
    let (index, temps) = banc.lecteur.position().unwrap();
    assert_eq!(index, 1);
    assert!((temps - 5.5).abs() < 0.05, "{temps}");
}

#[test]
fn en_pause_l_horloge_ne_bouge_pas() {
    let mut banc = Banc::nouveau(vec![image("a.png", 4.0), image("b.png", 6.0)]);
    banc.derouler(2.0);
    banc.lecteur.mettre_en_pause();
    let avant = banc.lecteur.position();
    banc.derouler(10.0);
    assert_eq!(banc.lecteur.position(), avant);
    banc.lecteur.demarrer();
    banc.derouler(2.2);
    assert_eq!(banc.a_l_ecran(), "b.png");
}

#[test]
fn tete_de_lecture_au_milieu_d_une_video_et_d_un_dossier() {
    let elements = vec![video("v.mp4", 10.0), dossier("d", 3.0, 30.0)];
    let mut banc = Banc::nouveau(elements);
    banc.lecteur.mettre_en_pause();
    banc.monde.dossiers.insert("d".into(), vec!["a.png", "b.png", "c.png"]);
    banc.lecteur.aller_a(0, 6.0);
    banc.pas();
    assert_eq!(banc.lecteur.composition().principale.unwrap().depart, 6.0);
    // 13 s : un tour complet de 9 s, puis 4 s, donc dans « b ».
    banc.lecteur.aller_a(1, 13.0);
    banc.pas();
    assert_eq!(banc.a_l_ecran(), "b.png");
    banc.lecteur.demarrer();
    assert_eq!(banc.derouler(2.5), suite(&[("b.png", 2.0), ("c.png", 0.5)]));
}

#[test]
fn modifier_un_autre_element_ne_coupe_pas_l_apercu() {
    let mut elements = vec![image("a.png", 4.0), image("b.png", 6.0)];
    let mut banc = Banc::nouveau(elements.clone());
    banc.derouler(1.0);
    let avant = banc.lecteur.composition().principale.unwrap().id;
    elements[1].duree = 20.0;
    elements.swap(0, 1);
    banc.lecteur.definir(elements.clone());
    banc.pas();
    assert_eq!(banc.lecteur.composition().principale.unwrap().id, avant);
    assert_eq!(banc.lecteur.position().unwrap().0, 1);

    elements.remove(1);
    banc.lecteur.definir(elements);
    banc.pas();
    assert_eq!(banc.a_l_ecran(), "b.png");
    banc.lecteur.definir(Vec::new());
    banc.pas();
    assert_eq!(banc.a_l_ecran(), "noir");
}

#[test]
fn dossier_inacheve_continue_a_la_boucle_suivante() {
    let mut banc = Banc::nouveau(vec![dossier("d", 3.0, 7.0), image("fin.png", 1.0)]);
    banc.monde.dossiers.insert("d".into(), vec!["a.png", "b.png", "c.png", "d.png"]);
    let vu = banc.derouler(23.9);
    let attendu = [
        ("a.png", 3.0),
        ("b.png", 3.0),
        ("c.png", 1.0),
        ("fin.png", 1.0),
        // « c » n'avait eu qu'une seconde : il termine son temps, puis la suite s'enchaîne.
        ("c.png", 2.0),
        ("d.png", 3.0),
        ("a.png", 2.0),
        ("fin.png", 1.0),
        ("a.png", 1.0),
        ("b.png", 3.0),
        ("c.png", 3.0),
        ("fin.png", 0.9),
    ];
    assert_eq!(vu, suite(&attendu));
}

#[test]
fn dossier_arrete_pile_entre_deux_fichiers() {
    let mut banc = Banc::nouveau(vec![dossier("d", 3.0, 6.0), image("fin.png", 1.0)]);
    banc.monde.dossiers.insert("d".into(), vec!["a.png", "b.png", "c.png"]);
    assert_eq!(banc.noms(13.5), ["a.png", "b.png", "fin.png", "c.png", "a.png", "fin.png"]);
}

#[test]
fn dossier_seul_dans_le_modele_continue_aussi() {
    let mut banc = Banc::nouveau(vec![dossier("d", 2.0, 4.0)]);
    banc.monde.dossiers.insert("d".into(), vec!["a.png", "b.png", "c.png"]);
    assert_eq!(banc.noms(9.5), ["a.png", "b.png", "c.png", "a.png", "b.png"]);
}

#[test]
fn video_de_dossier_repart_du_debut_par_defaut() {
    let mut banc = Banc::nouveau(vec![dossier("d", 10.0, 4.0), image("fin.png", 1.0)]);
    banc.monde.dossiers.insert("d".into(), vec!["v.mp4", "b.png"]);
    banc.monde.durees_video.insert("v.mp4".into(), 7.0);
    banc.derouler(5.5);
    let vue = banc.lecteur.composition().principale.unwrap();
    assert!(vue.depart < 0.1, "la vidéo entière recommence : {}", vue.depart);
    assert_eq!(banc.noms(3.0), ["v.mp4"]);
}

#[test]
fn video_de_dossier_reprend_au_milieu_si_demande() {
    let mut element = dossier("d", 10.0, 4.0);
    let Source::Dossier(reglages) = &mut element.source else { unreachable!() };
    reglages.lecture_video = crate::modele::LectureVideo::Reprise;
    let mut banc = Banc::nouveau(vec![element, image("fin.png", 1.0)]);
    banc.monde.dossiers.insert("d".into(), vec!["v.mp4", "b.png"]);
    banc.monde.durees_video.insert("v.mp4".into(), 7.0);
    banc.derouler(5.5);
    let vue = banc.lecteur.composition().principale.unwrap();
    assert!((vue.depart - 4.0).abs() < 0.1, "{}", vue.depart);
    assert_eq!(banc.noms(3.0), ["v.mp4", "b.png"]);
}

#[test]
fn media_desactive_d_un_dossier_est_saute() {
    let mut element = dossier("d", 2.0, 6.0);
    let Source::Dossier(reglages) = &mut element.source else { unreachable!() };
    reglages.reglage_mut("b.png").actif = false;
    let mut banc = Banc::nouveau(vec![element, image("fin.png", 1.0)]);
    banc.monde.dossiers.insert("d".into(), vec!["a.png", "b.png", "c.png"]);
    assert_eq!(banc.noms(6.5), ["a.png", "c.png", "a.png", "fin.png"]);
}

#[test]
fn video_de_dossier_peut_garder_sa_duree_reelle() {
    let mut element = dossier("d", 3.0, 12.0);
    let Source::Dossier(reglages) = &mut element.source else { unreachable!() };
    reglages.reglage_mut("v.mp4").duree_reelle = true;
    let mut banc = Banc::nouveau(vec![element]);
    banc.monde.dossiers.insert("d".into(), vec!["v.mp4", "z.png"]);
    banc.monde.durees_video.insert("v.mp4".into(), 5.0);
    let vu = banc.derouler(8.0);
    assert_eq!(vu, suite(&[("v.mp4", 5.0), ("z.png", 3.0)]));
}

#[test]
fn dossier_sans_media_actif_est_saute() {
    let mut element = dossier("d", 2.0, 6.0);
    let Source::Dossier(reglages) = &mut element.source else { unreachable!() };
    reglages.reglage_mut("a.png").actif = false;
    let id = element.id;
    let mut banc = Banc::nouveau(vec![element, image("fin.png", 2.0)]);
    banc.monde.dossiers.insert("d".into(), vec!["a.png"]);
    assert_eq!(banc.noms(3.0), ["fin.png"]);
    assert_eq!(
        banc.lecteur.evenements(),
        [Evenement::Saute { element: id, raison: "aucun média activé dans le dossier".into() }]
    );
}

#[test]
fn dossier_qui_a_tout_montre_repart_du_premier_fichier() {
    let mut banc = Banc::nouveau(vec![dossier("d", 2.0, 5.0), image("fin.png", 1.0)]);
    banc.monde.dossiers.insert("d".into(), vec!["a.png", "b.png"]);
    let vu = banc.derouler(7.9);
    let attendu =
        [("a.png", 2.0), ("b.png", 2.0), ("a.png", 1.0), ("fin.png", 1.0), ("a.png", 1.9)];
    assert_eq!(vu, suite(&attendu));
}

#[test]
fn meme_dossier_deux_fois_le_bloc_suivant_continue() {
    let mut banc = Banc::nouveau(vec![
        dossier("d", 2.0, 4.0),
        image("fin.png", 1.0),
        dossier("d", 2.0, 4.0),
        image("fin2.png", 1.0),
    ]);
    banc.monde.dossiers.insert("d".into(), vec!["a.png", "b.png", "c.png", "d.png"]);
    assert_eq!(banc.noms(10.0), ["a.png", "b.png", "fin.png", "c.png", "d.png", "fin2.png"]);
}

#[test]
fn meme_dossier_colle_le_suivant_attend_la_fin_du_premier() {
    let mut banc = Banc::nouveau(vec![dossier("d", 2.0, 4.0), dossier("d", 2.0, 4.0)]);
    banc.monde.dossiers.insert("d".into(), vec!["a.png", "b.png", "c.png", "d.png"]);
    assert_eq!(banc.noms(8.5), ["a.png", "b.png", "c.png", "d.png", "a.png"]);
}

#[test]
fn meme_dossier_tout_defile_le_suivant_recommence() {
    let mut banc =
        Banc::nouveau(vec![dossier("d", 2.0, 5.0), image("fin.png", 1.0), dossier("d", 2.0, 4.0)]);
    banc.monde.dossiers.insert("d".into(), vec!["a.png", "b.png"]);
    assert_eq!(banc.noms(10.5), ["a.png", "b.png", "a.png", "fin.png", "a.png", "b.png", "a.png"]);
}

#[test]
fn meme_dossier_reprend_le_fichier_interrompu() {
    let mut banc =
        Banc::nouveau(vec![dossier("d", 3.0, 4.0), image("fin.png", 1.0), dossier("d", 3.0, 5.0)]);
    banc.monde.dossiers.insert("d".into(), vec!["a.png", "b.png", "c.png"]);
    let vu = banc.derouler(10.5);
    assert_eq!(
        vu,
        suite(&[
            ("a.png", 3.0),
            ("b.png", 1.0),
            ("fin.png", 1.0),
            ("b.png", 2.0),
            ("c.png", 3.0),
            ("a.png", 0.5),
        ])
    );
}

#[test]
fn dossiers_differents_defilent_chacun_de_leur_cote() {
    let mut banc = Banc::nouveau(vec![
        dossier("d1", 2.0, 2.0),
        dossier("d2", 2.0, 2.0),
        image("fin.png", 1.0),
    ]);
    banc.monde.dossiers.insert("d1".into(), vec!["a.png", "b.png"]);
    banc.monde.dossiers.insert("d2".into(), vec!["x.png", "y.png"]);
    assert_eq!(banc.noms(7.5), ["a.png", "x.png", "fin.png", "b.png", "y.png"]);
}

#[test]
fn meme_dossier_la_boucle_reprend_apres_le_dernier_bloc() {
    let mut banc = Banc::nouveau(vec![
        dossier("d", 2.0, 4.0),
        image("fin.png", 1.0),
        dossier("d", 2.0, 4.0),
        image("fin2.png", 1.0),
    ]);
    banc.monde.dossiers.insert("d".into(), vec!["a.png", "b.png", "c.png", "d.png", "e.png"]);
    assert_eq!(
        banc.noms(20.0),
        [
            "a.png", "b.png", "fin.png", "c.png", "d.png", "fin2.png", "e.png", "a.png", "fin.png",
            "b.png", "c.png", "fin2.png"
        ]
    );
}

#[test]
fn dossier_inacheve_dont_le_fichier_suivant_a_disparu() {
    let mut banc = Banc::nouveau(vec![dossier("d", 2.0, 2.0), image("fin.png", 4.0)]);
    banc.monde.dossiers.insert("d".into(), vec!["a.png", "b.png", "c.png"]);
    assert_eq!(banc.noms(2.5), ["a.png", "fin.png"]);
    banc.monde.dossiers.insert("d".into(), vec!["a.png", "c.png"]);
    assert_eq!(banc.noms(5.0), ["fin.png", "c.png"]);
}

#[test]
fn nouvelle_diffusion_depuis_le_debut_du_modele_et_des_dossiers() {
    let mut banc = Banc::nouveau(vec![dossier("d", 2.0, 2.0), image("fin.png", 1.0)]);
    banc.monde.dossiers.insert("d".into(), vec!["a.png", "b.png", "c.png"]);
    banc.derouler(4.0);
    assert_eq!(banc.a_l_ecran(), "b.png");
    banc.lecteur.demarrer_du_debut();
    banc.pas();
    assert_eq!(banc.a_l_ecran(), "a.png");
    assert!(banc.lecteur.position().unwrap().1 < 0.1);
}

#[test]
fn duree_de_transition_propre_ou_de_base() {
    let elements: Vec<Element> = [("a.png", Some(3.0)), ("b.png", None), ("c.png", Some(9.0))]
        .into_iter()
        .map(|(nom, duree_transition)| Element {
            transition: Transition::Fondu,
            duree_transition,
            ..image(nom, 4.0)
        })
        .collect();
    let mut banc = Banc::nouveau(elements);
    banc.lecteur.definir_duree_transition(2.0);
    let avancement = |banc: &Banc| banc.lecteur.composition().sortante.map_or(1.0, |s| s.2);
    banc.derouler(5.5);
    assert!((avancement(&banc) - 0.5).abs() < 0.02, "durée propre : {}", avancement(&banc));
    banc.derouler(3.5);
    assert!((avancement(&banc) - 0.5).abs() < 0.02, "durée de base : {}", avancement(&banc));
    // Plus longue que l'élément qui arrive : elle s'étale sur tout cet élément, pas au-delà.
    banc.derouler(5.0);
    assert!((avancement(&banc) - 0.5).abs() < 0.02, "durée bornée : {}", avancement(&banc));
}

#[test]
fn camera_revenue_ne_coupe_pas_l_element_affiche() {
    let mut banc =
        Banc::nouveau(vec![image("a.png", 3.0), camera("cam1", 3.0), image("b.png", 8.0)]);
    banc.monde.pannes.insert("cam1".into());
    banc.derouler(4.0);
    assert_eq!(banc.a_l_ecran(), "b.png");
    banc.monde.pannes.clear();
    let vu = banc.derouler(11.0);
    assert_eq!(vu, suite(&[("b.png", 7.0), ("a.png", 3.0), ("cam1", 1.0)]));
}

impl Banc {
    fn releve(&mut self, elements: Vec<Element>, immediate: bool) {
        self.lecteur.preparer_releve(2, elements, Transition::Fondu, immediate);
    }
}

#[test]
fn passage_a_un_autre_modele_a_la_fin_de_l_element() {
    let mut banc = Banc::nouveau(vec![image("a.png", 4.0), image("b.png", 4.0)]);
    banc.derouler(1.0);
    banc.releve(vec![image("x.png", 2.0), image("y.png", 2.0)], false);
    assert_eq!(banc.derouler(2.9), suite(&[("a.png", 2.9)]));
    assert_eq!(banc.lecteur.programme(), 0);
    banc.derouler(0.6);
    assert_eq!((banc.a_l_ecran(), banc.lecteur.programme()), ("x.png".into(), 2));
    let (sortante, genre, avancement) = banc.lecteur.composition().sortante.unwrap();
    assert_eq!((cle(&sortante.contenu).as_str(), genre), ("a.png", Transition::Fondu));
    assert!((avancement - 0.5).abs() < 0.05, "{avancement}");
    // Le nouveau modèle part de son début, puis boucle sur lui-même.
    assert_eq!(banc.noms(5.0), ["x.png", "y.png", "x.png"]);
}

#[test]
fn passage_immediat_des_que_le_modele_est_charge() {
    let mut banc = Banc::nouveau(vec![image("a.png", 60.0)]);
    banc.derouler(1.0);
    banc.monde.lenteur = 2.0;
    banc.releve(vec![image("x.png", 5.0)], true);
    let vu = banc.derouler(4.0);
    assert_eq!(vu, suite(&[("a.png", 2.0), ("x.png", 2.0)]), "aucun noir pendant le chargement");
}

#[test]
fn releve_en_retard_garde_l_image_en_place() {
    let mut banc = Banc::nouveau(vec![image("a.png", 2.0), image("b.png", 2.0)]);
    banc.derouler(1.5);
    banc.monde.lenteur = 3.0;
    banc.releve(vec![image("x.png", 5.0)], false);
    assert_eq!(banc.noms(4.0), ["a.png", "x.png"]);
}

#[test]
fn passage_avance_puis_annule() {
    let mut banc = Banc::nouveau(vec![image("a.png", 60.0)]);
    banc.derouler(1.0);
    let suivant = vec![image("x.png", 5.0)];
    banc.releve(suivant.clone(), false);
    banc.derouler(1.0);
    let ouverts = banc.monde.ouverts.len();
    banc.releve(suivant.clone(), true);
    banc.pas();
    assert_eq!((banc.a_l_ecran().as_str(), ouverts), ("x.png", 2), "rien n'est rechargé");

    banc.releve(vec![image("z.png", 5.0)], false);
    banc.pas();
    banc.lecteur.annuler_releve();
    assert_eq!(banc.noms(9.0), ["x.png"]);
}

#[test]
fn releve_sans_element_disponible_laisse_le_modele_en_cours() {
    let mut banc = Banc::nouveau(vec![image("a.png", 2.0), image("b.png", 2.0)]);
    banc.monde.pannes.insert("cam9".into());
    banc.derouler(1.0);
    banc.releve(vec![camera("cam9", 5.0)], true);
    assert_eq!(banc.noms(4.0), ["a.png", "b.png", "a.png"]);
    assert_eq!(banc.lecteur.evenements().last(), Some(&Evenement::ReleveImpossible));
    assert_eq!(banc.lecteur.programme(), 0);
}

#[test]
fn releve_dont_le_premier_element_manque() {
    let mut banc = Banc::nouveau(vec![image("a.png", 2.0)]);
    banc.monde.pannes.insert("cam9".into());
    banc.derouler(1.0);
    banc.releve(vec![camera("cam9", 5.0), image("x.png", 5.0)], true);
    banc.pas();
    assert_eq!(banc.a_l_ecran(), "x.png");
}

#[test]
fn passage_immediat_attend_la_fin_de_la_transition_en_cours() {
    let mut premier = image("a.png", 3.0);
    premier.transition = Transition::Fondu;
    let mut banc = Banc::nouveau(vec![premier, image("b.png", 9.0)]);
    banc.derouler(3.2);
    banc.releve(vec![image("x.png", 5.0)], true);
    banc.derouler(0.5);
    assert_eq!(banc.a_l_ecran(), "b.png");
    banc.derouler(0.5);
    assert_eq!(banc.a_l_ecran(), "x.png");
}

#[test]
fn releve_apres_une_camera_perdue_au_mauvais_moment() {
    let mut banc = Banc::nouveau(vec![camera("cam1", 60.0), image("b.png", 9.0)]);
    banc.derouler(1.0);
    banc.monde.lenteur = 1.0;
    banc.releve(vec![image("x.png", 5.0)], false);
    banc.derouler(1.5);
    banc.monde.pannes.insert("cam1".into());
    let vu = banc.noms(2.0);
    assert_eq!(vu, ["x.png"], "la caméra coupée met fin à son élément");
}

#[test]
fn manuel_puis_retour_a_l_element_interrompu() {
    let mut banc = Banc::nouveau(vec![image("a.png", 4.0), image("b.png", 6.0)]);
    banc.derouler(6.0);
    banc.lecteur.montrer(image("m.png", 1.0), Transition::Fondu);
    banc.pas();
    assert_eq!(banc.a_l_ecran(), "m.png", "affichée tout de suite");
    assert_eq!(banc.lecteur.composition().sortante.unwrap().1, Transition::Fondu);
    assert_eq!(banc.noms(600.0), ["m.png"], "elle reste tant qu'on n'en change pas");
    let (rang, temps) = banc.lecteur.position().unwrap();
    assert!(rang == 1 && (temps - 6.0).abs() < 0.1, "tête de lecture à l'arrêt : {temps}");

    banc.lecteur.montrer(image("n.png", 1.0), Transition::Fondu);
    assert_eq!(banc.derouler(3.0), suite(&[("n.png", 3.0)]));
    banc.lecteur.revenir(Transition::Fondu);
    let vu = banc.derouler(5.0);
    assert_eq!(vu, suite(&[("b.png", 4.0), ("a.png", 1.0)]));
    assert!(!banc.lecteur.en_manuel());
}

#[test]
fn manuel_video_en_boucle_et_dossier_sans_fin() {
    let mut banc = Banc::nouveau(vec![image("a.png", 4.0)]);
    banc.monde.durees_video.insert("v.mp4".into(), 5.0);
    banc.monde.dossiers.insert("d".into(), vec!["x.png", "y.png"]);
    banc.derouler(1.0);
    banc.lecteur.montrer(video("v.mp4", 1.0), Transition::Coupe);
    assert_eq!(banc.derouler(12.0), suite(&[("v.mp4", 12.0)]));
    let temps = banc.lecteur.composition().principale.unwrap().temps;
    assert!((temps - 2.0).abs() < 0.2, "la vidéo a recommencé : {temps}");
    banc.lecteur.montrer(dossier("d", 2.0, 1.0), Transition::Coupe);
    let vu = banc.derouler(7.0);
    assert_eq!(vu, suite(&[("x.png", 2.0), ("y.png", 2.0), ("x.png", 2.0), ("y.png", 1.0)]));
}

#[test]
fn manuel_camera_debranchee_garde_sa_derniere_image() {
    let mut banc = Banc::nouveau(vec![image("a.png", 4.0)]);
    let cam = camera("cam1", 1.0);
    let id = cam.id;
    banc.derouler(1.0);
    banc.lecteur.montrer(cam, Transition::Fondu);
    banc.derouler(2.0);
    banc.monde.pannes.insert("cam1".into());
    assert_eq!(banc.noms(30.0), ["cam1"], "ni noir, ni autre source");
    let evenements = banc.lecteur.evenements();
    assert_eq!(evenements, [Evenement::Saute { element: id, raison: "absent".into() }]);
    banc.monde.pannes.clear();
    assert_eq!(banc.noms(5.0), ["cam1"]);
    assert_eq!(banc.lecteur.evenements(), [Evenement::Retabli { element: id }]);
}

#[test]
fn manuel_source_indisponible_ne_change_rien() {
    let mut banc = Banc::nouveau(vec![image("a.png", 2.0), image("b.png", 2.0)]);
    banc.monde.pannes.insert("cam9".into());
    banc.derouler(1.0);
    banc.lecteur.montrer(camera("cam9", 1.0), Transition::Fondu);
    assert_eq!(banc.noms(2.0), ["a.png", "b.png"]);
    assert!(!banc.lecteur.en_manuel());
}

#[test]
fn retour_au_milieu_d_un_dossier_et_d_une_video() {
    let mut banc = Banc::nouveau(vec![dossier("d", 3.0, 9.0), video("v.mp4", 10.0)]);
    banc.monde.dossiers.insert("d".into(), vec!["x.png", "y.png", "z.png"]);
    banc.derouler(4.0);
    banc.lecteur.montrer(image("m.png", 1.0), Transition::Coupe);
    banc.derouler(5.0);
    banc.lecteur.revenir(Transition::Coupe);
    let vu = banc.derouler(9.0);
    assert_eq!(vu, suite(&[("y.png", 2.0), ("z.png", 3.0), ("v.mp4", 4.0)]));
    banc.lecteur.montrer(image("m.png", 1.0), Transition::Coupe);
    banc.derouler(1.0);
    banc.lecteur.revenir(Transition::Coupe);
    banc.derouler(1.0);
    let vue = banc.lecteur.composition().principale.unwrap();
    assert!((vue.depart - 4.0).abs() < 0.1, "{}", vue.depart);
}

#[test]
fn retour_quand_la_camera_interrompue_a_disparu() {
    let mut banc = Banc::nouveau(vec![image("a.png", 2.0), camera("cam1", 9.0)]);
    banc.derouler(3.0);
    banc.lecteur.montrer(image("m.png", 1.0), Transition::Coupe);
    banc.derouler(1.0);
    banc.monde.pannes.insert("cam1".into());
    banc.lecteur.revenir(Transition::Coupe);
    banc.pas();
    assert_eq!(banc.a_l_ecran(), "a.png");
}

#[test]
fn passage_en_manuel_l_element_en_cours_reste() {
    let mut banc = Banc::nouveau(vec![video("v.mp4", 4.0), image("b.png", 4.0)]);
    banc.monde.durees_video.insert("v.mp4".into(), 5.0);
    banc.derouler(3.0);
    let avant = banc.lecteur.composition().principale.unwrap().id;
    banc.lecteur.garder();
    banc.pas();
    let vue = banc.lecteur.composition();
    assert_eq!(vue.principale.unwrap().id, avant, "la même lecture continue, sans coupure");
    assert!(vue.sortante.is_none() && banc.lecteur.en_manuel());
    // La vidéo va jusqu'à sa vraie fin, puis boucle.
    assert_eq!(banc.noms(20.0), ["v.mp4"]);
    banc.lecteur.revenir(Transition::Coupe);
    let vu = banc.derouler(3.0);
    assert_eq!(vu, suite(&[("v.mp4", 1.0), ("b.png", 2.0)]));
    assert!(!banc.lecteur.en_manuel());
}

#[test]
fn passage_en_manuel_pendant_un_dossier() {
    let mut banc = Banc::nouveau(vec![dossier("d", 2.0, 3.0), image("b.png", 2.0)]);
    banc.monde.dossiers.insert("d".into(), vec!["x.png", "y.png", "z.png"]);
    banc.derouler(1.0);
    banc.lecteur.garder();
    let vu = banc.derouler(7.0);
    assert_eq!(vu, suite(&[("x.png", 1.0), ("y.png", 2.0), ("z.png", 2.0), ("x.png", 2.0)]));
    banc.lecteur.montrer(image("m.png", 1.0), Transition::Coupe);
    banc.derouler(2.0);
    banc.lecteur.revenir(Transition::Coupe);
    let vu = banc.derouler(4.0);
    assert_eq!(vu, suite(&[("x.png", 1.0), ("y.png", 1.0), ("b.png", 2.0)]));
}

#[test]
fn passage_en_manuel_pendant_une_camera() {
    let mut banc = Banc::nouveau(vec![camera("cam1", 2.0), image("b.png", 2.0)]);
    banc.derouler(1.0);
    banc.lecteur.garder();
    assert_eq!(banc.noms(10.0), ["cam1"]);
    banc.monde.pannes.insert("cam1".into());
    assert_eq!(banc.noms(10.0), ["cam1"], "sa dernière image reste");
}

#[test]
fn aller_retour_immediat_ne_laisse_pas_en_manuel() {
    let mut banc = Banc::nouveau(vec![image("a.png", 2.0), image("b.png", 2.0)]);
    banc.derouler(1.0);
    banc.lecteur.garder();
    banc.lecteur.revenir(Transition::Coupe);
    assert_eq!(banc.derouler(2.0), suite(&[("a.png", 1.0), ("b.png", 1.0)]));
}
