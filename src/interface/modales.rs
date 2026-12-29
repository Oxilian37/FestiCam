//! Fenêtres de réglage et de choix, posées au-dessus de l'éditeur.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use egui::{Align, ComboBox, Context, Key, Layout, Ui, vec2};

use super::sources::groupe;
use super::style::Groupe;
use super::{Action, But, Demande, Interface, Suite, Suppression, Verification, style};
use crate::bibliotheque;
use crate::clavier::Raccourci;
use crate::dossier;
use crate::ecrans::{self, Ecran};
use crate::modele::{
    Cadrage, DUREE_MAX, DUREE_MIN, DUREE_TRANSITION_MAX, DUREE_TRANSITION_MIN, Dossier,
    LectureVideo, Ordre, Source, Transition,
};
use crate::moteur::Commande;
use crate::preferences::{Preferences, Touche};

const LARGEUR_LIBELLE: f32 = 180.0;

pub enum Modale {
    NonEnregistre(Suite),
    /// Éléments dont le fichier ou le dossier n'est plus à sa place.
    MediasPerdus(Vec<u64>),
    Verification(Verification),
    ChoixCamera {
        verification: Verification,
        memorisee: String,
        candidates: Vec<String>,
        choisie: String,
    },
    SansCamera {
        verification: Verification,
        memorisee: String,
    },
    ChoixEcran {
        rang: usize,
    },
    Camera {
        id: String,
        nom: String,
    },
    /// Choix d'une caméra trouvée, à ajouter à la bibliothèque.
    AjoutCamera {
        choisie: Option<String>,
    },
    /// Liaison, réglages et mise à jour des téléphones.
    Telephones,
    /// Nom demandé avant de ranger un modèle dans le dossier de FestiCam.
    NomModele {
        nom: String,
        suite: Option<Suite>,
        refus: Option<String>,
    },
    /// Modèles déjà rangés dans le dossier de FestiCam.
    OuvrirModele {
        modeles: Vec<std::path::PathBuf>,
        choisi: Option<usize>,
    },
    Proprietes(Box<Proprietes>),
    Parametres(Box<Parametres>),
    ConfirmerSuppression {
        texte: String,
        cible: Suppression,
    },
    MiseAJour,
    AjoutPhotomaton {
        telephone: String,
        dossier_telephone: String,
        destination: PathBuf,
        dossiers: Vec<String>,
    },
    Photomaton {
        id: String,
    },
}

/// Copie des réglages d'un élément : « Annuler » ne laisse aucune trace.
pub struct Proprietes {
    element: u64,
    source: Source,
    duree: f64,
    duree_propre: bool,
    duree_dossier: f64,
    cadrage: Cadrage,
    nom_camera: String,
    fichiers: Option<Fichiers>,
}

pub struct Parametres {
    copie: Preferences,
    /// Touche en cours de choix.
    ecoute: Option<Cible>,
    refus: Option<String>,
    /// Source dont les réglages sont dépliés.
    ouverte: Option<(usize, Option<Fichiers>)>,
}

#[derive(Clone, Copy, PartialEq)]
enum Cible {
    Manuel,
    Source(usize),
}

/// Un média d'un dossier, pour l'aperçu des réglages.
#[derive(Clone)]
struct FichierDossier {
    nom: String,
    chemin: PathBuf,
    video: bool,
}

/// Fichiers d'un dossier, lus en arrière-plan : un disque réseau peut être lent.
struct Fichiers {
    attendus: Receiver<Option<Vec<FichierDossier>>>,
    noms: Option<Option<Vec<FichierDossier>>>,
}

impl Fichiers {
    fn lire(source: &Source) -> Option<Self> {
        let Source::Dossier(dossier) = source else { return None };
        let chemin = dossier.chemin.clone();
        let (envoi, attendus) = channel();
        std::thread::spawn(move || {
            let liste = dossier::lister(&chemin, Ordre::Nom).ok();
            envoi.send(liste.map(|l| {
                l.into_iter()
                    .map(|f| FichierDossier {
                        nom: f.nom,
                        chemin: f.chemin,
                        video: f.genre == dossier::Genre::Video,
                    })
                    .collect()
            }))
        });
        Some(Self { attendus, noms: None })
    }

    fn noms(&mut self) -> &Option<Option<Vec<FichierDossier>>> {
        if let Ok(noms) = self.attendus.try_recv() {
            self.noms = Some(noms);
        }
        &self.noms
    }
}

enum Reponse {
    Rien,
    Fermer,
    Bouton(usize),
}

/// Fenêtre avec titre, croix et boutons. Le dernier bouton est le principal : Entrée l'actionne.
fn cadre(
    ctx: &Context,
    titre: &str,
    largeur: f32,
    boutons: &[&str],
    clavier: bool,
    contenu: impl FnOnce(&mut Ui),
) -> Reponse {
    let mut reponse = Reponse::Rien;
    // À lire avant le contenu : un champ qui valide sa saisie avec Entrée perd aussitôt le clavier.
    let occupe = ctx.egui_wants_keyboard_input() || egui::Popup::is_any_open(ctx) || !clavier;
    let largeur = largeur.min(ctx.content_rect().width() - 32.0);
    let fond = egui::Frame::new()
        .fill(style::CADRE)
        .stroke(egui::Stroke::new(1.0, style::TRAIT))
        .corner_radius(0);
    let modal = egui::Modal::new(egui::Id::unique(("modale", titre))).frame(fond).show(ctx, |ui| {
        ui.set_width(largeur);
        ui.spacing_mut().item_spacing.y = 0.0;
        let bande = |hauteur| egui::Frame::new().inner_margin(egui::Margin::symmetric(12, hauteur));
        bande(8).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if style::bouton_fermer(ui).clicked() {
                        reponse = Reponse::Fermer;
                    }
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        ui.add(egui::Label::new(style::titre(titre)).truncate());
                    });
                });
            });
        });
        trait_(ui);
        egui::Frame::new().inner_margin(14).show(ui, |ui| {
            ui.set_width(largeur - 28.0);
            ui.spacing_mut().item_spacing.y = 10.0;
            contenu(ui);
        });
        trait_(ui);
        bande(9).show(ui, |ui| {
            let place = vec2(ui.available_width(), 24.0);
            ui.allocate_ui_with_layout(place, Layout::right_to_left(Align::Center), |ui| {
                for (rang, texte) in boutons.iter().enumerate().rev() {
                    let principal = rang + 1 == boutons.len();
                    let bouton = if principal {
                        style::bouton_principal(texte)
                    } else {
                        egui::Button::new(*texte)
                    };
                    if ui.add(bouton).clicked() {
                        reponse = Reponse::Bouton(rang);
                    }
                }
            });
        });
    });
    if matches!(reponse, Reponse::Rien) && modal.backdrop_response.clicked() {
        reponse = Reponse::Fermer;
    }
    if !occupe && matches!(reponse, Reponse::Rien) {
        let touche = |touche| ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, touche));
        if touche(Key::Escape) {
            reponse = Reponse::Fermer;
        } else if touche(Key::Enter) {
            reponse = Reponse::Bouton(boutons.len() - 1);
        }
    }
    reponse
}

fn trait_(ui: &mut Ui) {
    let (place, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), egui::Sense::hover());
    ui.painter().rect_filled(place, 0.0, style::TRAIT);
}

fn ligne(ui: &mut Ui, libelle: &str, champ: impl FnOnce(&mut Ui)) {
    ui.horizontal(|ui| {
        let taille = vec2(LARGEUR_LIBELLE, 22.0);
        ui.allocate_ui_with_layout(taille, Layout::left_to_right(Align::Center), |ui| {
            ui.set_min_width(LARGEUR_LIBELLE);
            ui.add(egui::Label::new(egui::RichText::new(libelle).size(12.5)).truncate());
        });
        champ(ui);
    });
}

fn aide(ui: &mut Ui, texte: impl Into<String>) {
    ui.add(egui::Label::new(style::discret(texte)).wrap());
}

fn liste<T: PartialEq + Clone>(ui: &mut Ui, id: &str, valeur: &mut T, choix: &[(T, String)]) {
    let actuel = choix.iter().find(|(v, _)| v == valeur).map_or("", |(_, nom)| nom);
    ComboBox::from_id_salt(id)
        .width(ui.available_width())
        .selected_text(actuel)
        .truncate()
        .show_ui(ui, |ui| {
            for (possible, nom) in choix {
                ui.selectable_value(valeur, possible.clone(), nom);
            }
        });
}

fn champ_cadrage(ui: &mut Ui, id: &str, cadrage: &mut Cadrage) {
    ligne(ui, "Forme différente de l’écran", |ui| {
        liste(ui, id, cadrage, &Cadrage::TOUS.map(|c| (c, c.nom().to_string())));
    });
}

fn secondes(ui: &mut Ui, valeur: &mut f64) {
    style::champ_secondes(ui, valeur, DUREE_MIN..=DUREE_MAX);
    ui.label(style::discret("secondes"));
}

/// Intervalle, ordre, lecture des vidéos et réglages propres à certains fichiers.
fn reglages_dossier(ui: &mut Ui, dossier: &mut Dossier, fichiers: &mut Option<Fichiers>) {
    ligne(ui, "Intervalle global", |ui| secondes(ui, &mut dossier.intervalle));
    ligne(ui, "Ordre", |ui| {
        liste(ui, "ordre", &mut dossier.ordre, &Ordre::TOUS.map(|o| (o, o.nom().to_string())));
    });
    ligne(ui, "Lecture des vidéos", |ui| {
        liste(
            ui,
            "lecture-video",
            &mut dossier.lecture_video,
            &LectureVideo::TOUTES.map(|l| (l, l.nom().to_string())),
        );
    });
    let Some(fichiers) = fichiers else { return };
    ui.label(style::titre("Médias du dossier"));
    let fichiers_lus = match fichiers.noms() {
        None => return aide(ui, "Lecture du dossier…"),
        Some(None) => return aide(ui, "Dossier introuvable."),
        Some(Some(noms)) if noms.is_empty() => {
            return aide(ui, "Ce dossier ne contient ni image ni vidéo.");
        }
        Some(Some(noms)) => noms.clone(),
    };
    egui::ScrollArea::vertical().max_height(220.0).id_salt("fichiers").show(ui, |ui| {
        for fichier in &fichiers_lus {
            let nom = fichier.nom.as_str();
            ui.push_id(nom, |ui| {
                let mut actif = dossier.fichier_actif(nom);
                ui.horizontal(|ui| {
                    ui.checkbox(&mut actif, "");
                    ui.add(egui::Label::new(style::titre(nom)).truncate());
                });
                dossier.reglage_mut(nom).actif = actif;
                if !actif {
                    ui.label(style::discret("Désactivé, sauté à la lecture"));
                    dossier.nettoyer_fichier(nom);
                    return;
                }
                ligne(ui, "Durée", |ui| {
                    let propre = dossier.fichiers.get(nom).and_then(|r| r.duree);
                    let mut coche = propre.is_some();
                    ui.checkbox(&mut coche, "Durée propre");
                    match (coche, propre) {
                        (true, duree) => {
                            let mut duree = duree.unwrap_or(dossier.intervalle);
                            secondes(ui, &mut duree);
                            let reglage = dossier.reglage_mut(nom);
                            reglage.duree = Some(duree);
                            reglage.duree_reelle = false;
                        }
                        (false, _) => {
                            dossier.reglage_mut(nom).duree = None;
                            if fichier.video {
                                let mut reelle =
                                    dossier.fichiers.get(nom).is_some_and(|r| r.duree_reelle);
                                ui.checkbox(&mut reelle, "Durée réelle");
                                dossier.reglage_mut(nom).duree_reelle = reelle;
                                if !reelle {
                                    ui.label(style::discret("Intervalle global"));
                                }
                            } else {
                                ui.label(style::discret("Intervalle global"));
                            }
                        }
                    }
                });
                if fichier.video {
                    ligne(ui, "Lecture", |ui| {
                        let actuel = dossier.fichiers.get(nom).and_then(|r| r.lecture_video);
                        let mut perso = actuel.is_some();
                        ui.checkbox(&mut perso, "Choix propre");
                        let mut choix = actuel.unwrap_or(dossier.lecture_video);
                        if perso {
                            liste(
                                ui,
                                "lecture-fichier",
                                &mut choix,
                                &LectureVideo::TOUTES.map(|l| (l, l.nom().to_string())),
                            );
                        } else {
                            ui.label(style::discret(dossier.lecture_video.nom()));
                        }
                        dossier.reglage_mut(nom).lecture_video = perso.then_some(choix);
                    });
                }
                dossier.nettoyer_fichier(nom);
            });
        }
    });
}

impl Interface {
    fn reglages_dossier_avec_apercu(
        &mut self,
        ui: &mut Ui,
        dossier: &mut crate::modele::Dossier,
        fichiers: &mut Option<Fichiers>,
    ) {
        ligne(ui, "Intervalle global", |ui| secondes(ui, &mut dossier.intervalle));
        ligne(ui, "Ordre", |ui| {
            liste(ui, "ordre", &mut dossier.ordre, &Ordre::TOUS.map(|o| (o, o.nom().to_string())));
        });
        ligne(ui, "Lecture des vidéos", |ui| {
            liste(
                ui,
                "lecture-video-apercu",
                &mut dossier.lecture_video,
                &LectureVideo::TOUTES.map(|l| (l, l.nom().to_string())),
            );
        });
        let Some(fichiers) = fichiers else { return };
        ui.label(style::titre("Médias du dossier"));
        aide(ui, "Un média sans durée propre garde l’intervalle du dossier.");
        let noms = match fichiers.noms() {
            None => return aide(ui, "Lecture du dossier…"),
            Some(None) => return aide(ui, "Dossier introuvable."),
            Some(Some(noms)) if noms.is_empty() => {
                return aide(ui, "Ce dossier ne contient ni image ni vidéo.");
            }
            Some(Some(noms)) => noms.clone(),
        };
        let apercus: Vec<_> = noms
            .iter()
            .map(|fichier| {
                let (texture, _, _) = self.vignette(&fichier.chemin);
                (fichier.clone(), texture)
            })
            .collect();
        // `horizontal_wrapped` n'enveloppe pas les `Frame` : trop de médias élargissaient
        // la modale vers la droite au lieu de passer à la ligne et de défiler verticalement.
        let largeur_zone = ui.available_width();
        let espace = 8.0;
        let largeur_carte = 186.0;
        let colonnes =
            (((largeur_zone + espace) / (largeur_carte + espace)).floor() as usize).max(1);
        egui::ScrollArea::vertical()
            .max_height(280.0)
            .max_width(largeur_zone)
            .auto_shrink([false, true])
            .id_salt("fichiers")
            .show(ui, |ui| {
                ui.set_max_width(largeur_zone);
                ui.spacing_mut().item_spacing = vec2(espace, espace);
                for rangee in apercus.chunks(colonnes) {
                    ui.horizontal(|ui| {
                        for (fichier, texture) in rangee {
                            ui.push_id(&fichier.nom, |ui| {
                                ui.allocate_ui_with_layout(
                                    vec2(largeur_carte, 240.0),
                                    Layout::top_down(Align::Min),
                                    |ui| {
                                        ui.set_width(largeur_carte);
                                        egui::Frame::new()
                                            .fill(style::RELIEF)
                                            .stroke(egui::Stroke::new(1.0, style::TRAIT))
                                            .corner_radius(0)
                                            .inner_margin(8)
                                            .show(ui, |ui| {
                                                ui.set_width(168.0);
                                                let (cadre, _) = ui.allocate_exact_size(
                                                    vec2(168.0, 72.0),
                                                    egui::Sense::hover(),
                                                );
                                                ui.painter().rect_filled(
                                                    cadre,
                                                    0.0,
                                                    egui::Color32::BLACK,
                                                );
                                                match texture {
                                                    Some(image) => style::image_entiere(
                                                        ui.painter(),
                                                        image.texture,
                                                        image.taille,
                                                        cadre.shrink(1.0),
                                                    ),
                                                    None => {
                                                        ui.painter().text(
                                                            cadre.center(),
                                                            egui::Align2::CENTER_CENTER,
                                                            if fichier.video {
                                                                "▶ vidéo"
                                                            } else {
                                                                "…"
                                                            },
                                                            style::normal(12.0),
                                                            style::TEXTE,
                                                        );
                                                    }
                                                }
                                                let mut actif = dossier.fichier_actif(&fichier.nom);
                                                ui.horizontal(|ui| {
                                                    ui.checkbox(&mut actif, "");
                                                    ui.add(
                                                        egui::Label::new(style::titre(
                                                            &fichier.nom,
                                                        ))
                                                        .truncate(),
                                                    )
                                                    .on_hover_text(
                                                        fichier.chemin.display().to_string(),
                                                    );
                                                });
                                                dossier.reglage_mut(&fichier.nom).actif = actif;
                                                if !actif {
                                                    ui.label(style::discret(
                                                        "Désactivé, sauté à la lecture",
                                                    ));
                                                    dossier.nettoyer_fichier(&fichier.nom);
                                                    return;
                                                }
                                                let propre = dossier
                                                    .fichiers
                                                    .get(&fichier.nom)
                                                    .and_then(|r| r.duree);
                                                let mut coche = propre.is_some();
                                                ui.checkbox(&mut coche, "Durée propre");
                                                match (coche, propre) {
                                                    (true, duree) => {
                                                        let mut duree =
                                                            duree.unwrap_or(dossier.intervalle);
                                                        secondes(ui, &mut duree);
                                                        let reglage =
                                                            dossier.reglage_mut(&fichier.nom);
                                                        reglage.duree = Some(duree);
                                                        reglage.duree_reelle = false;
                                                    }
                                                    (false, _) => {
                                                        dossier.reglage_mut(&fichier.nom).duree =
                                                            None;
                                                        if fichier.video {
                                                            let mut reelle = dossier
                                                                .fichiers
                                                                .get(&fichier.nom)
                                                                .is_some_and(|r| r.duree_reelle);
                                                            ui.checkbox(
                                                                &mut reelle,
                                                                "Durée réelle",
                                                            );
                                                            dossier
                                                                .reglage_mut(&fichier.nom)
                                                                .duree_reelle = reelle;
                                                            if !reelle {
                                                                ui.label(style::discret(
                                                                    "Intervalle du dossier",
                                                                ));
                                                            }
                                                        } else {
                                                            ui.label(style::discret(
                                                                "Intervalle du dossier",
                                                            ));
                                                        }
                                                    }
                                                }
                                                if fichier.video {
                                                    let actuel = dossier
                                                        .fichiers
                                                        .get(&fichier.nom)
                                                        .and_then(|r| r.lecture_video);
                                                    let mut perso = actuel.is_some();
                                                    ui.checkbox(&mut perso, "Choix propre");
                                                    let mut choix =
                                                        actuel.unwrap_or(dossier.lecture_video);
                                                    if perso {
                                                        liste(
                                                            ui,
                                                            "lecture-fichier",
                                                            &mut choix,
                                                            &LectureVideo::TOUTES
                                                                .map(|l| (l, l.nom().to_string())),
                                                        );
                                                    } else {
                                                        ui.label(style::discret(
                                                            dossier.lecture_video.nom(),
                                                        ));
                                                    }
                                                    dossier
                                                        .reglage_mut(&fichier.nom)
                                                        .lecture_video = perso.then_some(choix);
                                                }
                                                dossier.nettoyer_fichier(&fichier.nom);
                                            });
                                    },
                                );
                            });
                        }
                    });
                }
            });
    }

    pub(super) fn ouvrir_proprietes(&mut self, id: u64) {
        let Some(element) = self.element(id).filter(|_| !self.verrouille()) else { return };
        self.modale = Some(Modale::Proprietes(Box::new(Proprietes {
            element: id,
            duree: element.duree,
            duree_propre: element.duree_propre,
            duree_dossier: self.document.modele.duree_dossier,
            cadrage: element.cadrage,
            nom_camera: self.nom_element(element),
            fichiers: Fichiers::lire(&element.source),
            source: element.source.clone(),
        })));
    }

    pub(super) fn ouvrir_parametres(&mut self) {
        self.modale = Some(Modale::Parametres(Box::new(Parametres {
            copie: self.preferences.clone(),
            ecoute: None,
            refus: None,
            ouverte: None,
        })));
    }

    pub(super) fn modales(&mut self, ctx: &Context) {
        let Some(modale) = self.modale.take() else { return };
        // Chaque fenêtre rend celle à montrer ensuite ; une action peut aussi en avoir ouvert une.
        let suivante = match modale {
            Modale::NonEnregistre(suite) => self.non_enregistre(ctx, suite),
            Modale::MediasPerdus(perdus) => self.medias_perdus(ctx, perdus),
            Modale::Verification(verification) => verification_en_cours(ctx, verification),
            Modale::ChoixCamera { verification, memorisee, candidates, choisie } => {
                self.choix_camera(ctx, verification, memorisee, candidates, choisie)
            }
            Modale::SansCamera { verification, memorisee } => {
                self.aucune_camera(ctx, verification, memorisee)
            }
            Modale::ChoixEcran { rang } => self.choix_ecran(ctx, rang),
            Modale::Camera { id, nom } => self.camera(ctx, id, nom),
            Modale::AjoutCamera { choisie } => self.ajout_camera(ctx, choisie),
            Modale::Telephones => self.telephones(ctx),
            Modale::NomModele { nom, suite, refus } => self.demander_nom(ctx, nom, suite, refus),
            Modale::OuvrirModele { modeles, choisi } => self.ouvrir_modele(ctx, modeles, choisi),
            Modale::Proprietes(proprietes) => self.proprietes(ctx, proprietes),
            Modale::Parametres(parametres) => self.parametres(ctx, parametres),
            Modale::ConfirmerSuppression { texte, cible } => {
                self.confirmer_suppression(ctx, texte, cible)
            }
            Modale::MiseAJour => self.mise_a_jour(ctx),
            Modale::AjoutPhotomaton { telephone, dossier_telephone, destination, dossiers } => {
                self.ajout_photomaton(ctx, telephone, dossier_telephone, destination, dossiers)
            }
            Modale::Photomaton { id } => self.photomaton(ctx, id),
        };
        if suivante.is_some() {
            self.modale = suivante;
        }
    }

    fn non_enregistre(&mut self, ctx: &Context, suite: Suite) -> Option<Modale> {
        let nom = self.document.modele.nom.clone();
        let boutons = ["Annuler", "Ne pas enregistrer", "Enregistrer"];
        match cadre(ctx, "Modifications non enregistrées", 440.0, &boutons, true, |ui| {
            ui.label(format!("Enregistrer les modifications de « {nom} » ?"));
        }) {
            Reponse::Rien => return Some(Modale::NonEnregistre(suite)),
            Reponse::Bouton(1) => {
                // Un modèle déjà diffusé reste au projecteur tel qu'il est.
                self.continuer(suite);
            }
            Reponse::Bouton(2) => self.enregistrer(Some(suite)),
            _ => {}
        }
        None
    }

    fn medias_perdus(&mut self, ctx: &Context, perdus: Vec<u64>) -> Option<Modale> {
        let lignes: Vec<(u64, String, String)> = perdus
            .iter()
            .filter_map(|id| self.element(*id))
            .map(|e| {
                let chemin = e.source.chemin().and_then(Path::parent);
                let dossier = chemin.map(|c| c.display().to_string()).unwrap_or_default();
                (e.id, e.source.nom(), dossier)
            })
            .collect();
        let mut retrouver = None;
        let reponse = cadre(ctx, "Médias introuvables", 520.0, &["Continuer"], true, |ui| {
            aide(
                ui,
                "Ces médias ont été déplacés ou supprimés. Indiquez leur nouvel emplacement, sinon \
                 ils seront sautés.",
            );
            egui::ScrollArea::vertical().max_height(260.0).show(ui, |ui| {
                for (id, nom, dossier) in &lignes {
                    ui.horizontal(|ui| {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui.button("Retrouver…").clicked() {
                                retrouver = Some(*id);
                            }
                            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                                ui.add(egui::Label::new(style::titre(nom)).truncate());
                                ui.add(egui::Label::new(style::discret(dossier)).truncate());
                            });
                        });
                    });
                }
            });
        });
        if let Some(element) = retrouver {
            self.choisir_fichiers(Demande::Retrouver { element });
        }
        matches!(reponse, Reponse::Rien).then_some(Modale::MediasPerdus(perdus))
    }

    fn choix_camera(
        &mut self,
        ctx: &Context,
        mut verification: Verification,
        memorisee: String,
        candidates: Vec<String>,
        mut choisie: String,
    ) -> Option<Modale> {
        let nom =
            |id: &String| self.preferences.nom_camera(id).unwrap_or("Caméra inconnue").to_string();
        let choix: Vec<(String, String)> =
            candidates.iter().map(|id| (id.clone(), nom(id))).collect();
        match cadre(ctx, "Quelle caméra utiliser ?", 460.0, &["Annuler", "Utiliser"], true, |ui| {
            aide(ui, format!("« {} » n’est pas disponible.", nom(&memorisee)));
            for (id, nom) in &choix {
                ui.radio_value(&mut choisie, id.clone(), nom);
            }
        }) {
            Reponse::Rien => {
                Some(Modale::ChoixCamera { verification, memorisee, candidates, choisie })
            }
            Reponse::Bouton(1) => {
                verification.choix.insert(memorisee, choisie);
                Some(Modale::Verification(verification))
            }
            _ => None,
        }
    }

    fn aucune_camera(
        &mut self,
        ctx: &Context,
        verification: Verification,
        memorisee: String,
    ) -> Option<Modale> {
        let nom = self.preferences.nom_camera(&memorisee).unwrap_or("cette caméra").to_string();
        let etats: Vec<String> = self
            .publication
            .cameras
            .iter()
            .filter_map(|c| match self.publication.etats.get(&c.id) {
                Some(crate::cameras::Etat::Indisponible(raison)) => {
                    let nom = self.preferences.nom_camera(&c.id).unwrap_or("Caméra");
                    Some(format!("« {nom} » : {raison}."))
                }
                _ => None,
            })
            .collect();
        let boutons = ["Annuler", "Retirer l’élément", "Changer de modèle", "Réessayer"];
        match cadre(ctx, "Aucune caméra disponible", 500.0, &boutons, true, |ui| {
            ui.add(
                egui::Label::new(format!(
                    "Le modèle utilise « {nom} », et aucune caméra n’est libre. La diffusion n’a \
                     pas démarré."
                ))
                .wrap(),
            );
            for etat in &etats {
                aide(ui, etat);
            }
            aide(
                ui,
                "Branchez une caméra puis réessayez, changez de modèle, ou retirez l’élément.",
            );
        }) {
            Reponse::Rien => return Some(Modale::SansCamera { verification, memorisee }),
            Reponse::Bouton(1) => {
                self.memoriser();
                self.document.modele.elements.retain(|e| {
                    !matches!(&e.source, Source::Camera { identifiant, .. } if *identifiant == memorisee)
                });
                if self.document.modele.elements.is_empty() {
                    self.message("Le modèle est vide : la diffusion n’a pas démarré.", None);
                } else {
                    self.verifier(verification.but);
                }
            }
            Reponse::Bouton(2) => self.demander(Suite::Ouvrir),
            Reponse::Bouton(3) => self.verifier(verification.but),
            _ => {}
        }
        None
    }

    fn choix_ecran(&mut self, ctx: &Context, mut rang: usize) -> Option<Modale> {
        rang = rang.min(self.ecrans.len().saturating_sub(1));
        let choix: Vec<(usize, String)> =
            (0..self.ecrans.len()).map(|r| (r, ecrans::libelle(&self.ecrans, r))).collect();
        let ecran = self.ecrans.get(rang).cloned();
        let boutons = ["Annuler", "Diffuser"];
        let reponse = cadre(ctx, "Diffuser sur quel écran ?", 460.0, &boutons, true, |ui| {
            liste(ui, "ecran", &mut rang, &choix);
            let choisi = self.ecrans.get(rang);
            if choisi.is_some()
                && choisi.map(|e| &e.nom) == self.ecran_editeur.as_ref().map(|e| &e.nom)
            {
                aide(
                    ui,
                    "C’est l’écran de l’éditeur : la diffusion le recouvrira. Échap l’arrête.",
                );
            }
        });
        match (reponse, ecran) {
            (Reponse::Rien, _) => return Some(Modale::ChoixEcran { rang }),
            (Reponse::Bouton(1), Some(ecran)) => self.verifier(But::Diffuser(ecran)),
            _ => {}
        }
        None
    }

    /// Nom donné par le système à une caméra branchée.
    fn identite(&self, id: &str) -> String {
        let presente = self.publication.cameras.iter().find(|c| c.id == id);
        presente.map_or("Débranchée".into(), |c| c.nom_systeme.clone())
    }

    fn renommer_camera(&mut self, id: &str, nom: &str) {
        let nom = nom.trim();
        if !nom.is_empty() {
            self.preferences.cameras.insert(id.to_string(), nom.to_string());
        }
    }

    fn ajout_camera(&mut self, ctx: &Context, mut choisie: Option<String>) -> Option<Modale> {
        let cameras = self.publication.cameras.clone();
        let mut ajout = false;
        let reponse =
            cadre(ctx, "Ajouter une caméra", 460.0, &["Annuler", "Ajouter"], true, |ui| {
                if cameras.is_empty() {
                    ui.label("Aucune caméra trouvée.");
                    return;
                }
                for camera in &cameras {
                    let nom =
                        self.preferences.nom_camera(&camera.id).unwrap_or(&camera.nom_systeme);
                    let deja = self.preferences.camera_ajoutee(&camera.id);
                    let telephone = camera.id.starts_with("android:");
                    let badge = if telephone { "TEL" } else { "CAM" };
                    let etat = match self.publication.etats.get(&camera.id) {
                        Some(crate::cameras::Etat::Active) => "disponible",
                        Some(crate::cameras::Etat::Indisponible(_)) => "indisponible",
                        _ => "ouverture…",
                    };
                    let detail = if deja {
                        format!("Déjà dans la bibliothèque · {etat}")
                    } else if telephone {
                        format!("Téléphone USB · FestiCam Caméra · {etat}")
                    } else {
                        format!("{} · {etat}", camera.nom_systeme)
                    };
                    let selection = choisie.as_deref() == Some(camera.id.as_str());
                    if style::carte_choix_badge(ui, selection, Some(badge), nom, &detail).clicked()
                        && !deja
                    {
                        choisie = Some(camera.id.clone());
                    }
                    ui.add_space(6.0);
                }
            });
        match reponse {
            Reponse::Rien => return Some(Modale::AjoutCamera { choisie }),
            Reponse::Bouton(1) => ajout = true,
            _ => {}
        }
        if ajout
            && let Some(id) = choisie
            && !self.preferences.camera_ajoutee(&id)
        {
            self.preferences.ajouter_camera(id);
        }
        None
    }

    fn demander_nom(
        &mut self,
        ctx: &Context,
        mut nom: String,
        suite: Option<Suite>,
        mut refus: Option<String>,
    ) -> Option<Modale> {
        let mut valider = false;
        let reponse =
            cadre(ctx, "Nom du modèle", 420.0, &["Annuler", "Enregistrer"], false, |ui| {
                let champ =
                    ui.add(egui::TextEdit::singleline(&mut nom).desired_width(f32::INFINITY));
                if champ.lost_focus() && ui.input(|entree| entree.key_pressed(egui::Key::Enter)) {
                    valider = true;
                }
                if ui.memory(|memoire| memoire.focused().is_none()) {
                    champ.request_focus();
                }
                if let Some(refus) = &refus {
                    ui.label(refus);
                }
            });
        if valider || matches!(reponse, Reponse::Bouton(1)) {
            if let Err(message) = self.ranger(&nom, suite.clone()) {
                refus = Some(message);
            } else {
                return None;
            }
        } else if matches!(reponse, Reponse::Rien) {
            return Some(Modale::NomModele { nom, suite, refus });
        } else {
            return None;
        }
        Some(Modale::NomModele { nom, suite, refus })
    }

    fn ouvrir_modele(
        &mut self,
        ctx: &Context,
        modeles: Vec<std::path::PathBuf>,
        mut choisi: Option<usize>,
    ) -> Option<Modale> {
        let reponse = cadre(ctx, "Ouvrir un modèle", 460.0, &["Annuler", "Ouvrir"], true, |ui| {
            if modeles.is_empty() {
                ui.label("Aucun modèle rangé.");
                return;
            }
            egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
                for (rang, chemin) in modeles.iter().enumerate() {
                    let nom = chemin
                        .file_stem()
                        .map(|nom| nom.to_string_lossy().into_owned())
                        .unwrap_or_default();
                    let detail = detail_modele(chemin);
                    if style::carte_choix_badge(
                        ui,
                        choisi == Some(rang),
                        Some("MOD"),
                        &nom,
                        &detail,
                    )
                    .clicked()
                    {
                        choisi = Some(rang);
                    }
                    ui.add_space(6.0);
                }
            });
        });
        match reponse {
            Reponse::Rien => Some(Modale::OuvrirModele { modeles, choisi }),
            Reponse::Bouton(1) => {
                if let Some(chemin) = choisi.and_then(|rang| modeles.get(rang)) {
                    self.ouvrir(chemin);
                }
                None
            }
            _ => None,
        }
    }

    fn telephones(&mut self, ctx: &Context) -> Option<Modale> {
        let telephones = self.publication.telephones.clone();
        let probleme = self.publication.probleme_telephones.clone();
        let avis = self.publication.avis_telephone.clone();
        let mut demande = None;
        let mut reglages = Vec::new();
        let reponse = cadre(ctx, "Webcam téléphone", 520.0, &["Fermer"], false, |ui| {
            if let Some(probleme) = &probleme {
                ui.label(probleme);
            }
            if telephones.is_empty() {
                ui.label("Aucun téléphone branché.");
            }
            for telephone in &telephones {
                ui.label(style::titre(&telephone.nom));
                ui.label(style::discret(crate::cameras::telephones::explication(telephone)));
                if telephone.mise_a_jour && ui.button("Mettre à jour FestiCam Caméra").clicked() {
                    demande = Some(telephone.id.clone());
                }
                if let Some(etat) = &telephone.etat {
                    let mut objectif = etat.objectif;
                    let mut qualite = etat.qualite;
                    let mut rotation = etat.rotation;
                    let mut miroir = etat.miroir;
                    ui.columns(2, |colonnes| {
                        colonnes[0].label(style::discret("Objectif"));
                        let objectifs: Vec<_> = [
                            (festicam_telephones::Objectif::Arriere, "Arrière"),
                            (festicam_telephones::Objectif::Avant, "Avant"),
                        ]
                        .into_iter()
                        .filter(|(valeur, _)| etat.objectifs.contains(valeur))
                        .collect();
                        let noms: Vec<&str> = objectifs.iter().map(|(_, nom)| *nom).collect();
                        let actuel = objectifs
                            .iter()
                            .position(|(valeur, _)| *valeur == objectif)
                            .unwrap_or(0);
                        if let Some(rang) = style::segments(&mut colonnes[0], &noms, actuel) {
                            objectif = objectifs[rang].0;
                        }
                        colonnes[1].label(style::discret("Qualité"));
                        let qualites: Vec<String> =
                            etat.qualites.iter().map(ToString::to_string).collect();
                        let noms: Vec<&str> = qualites.iter().map(String::as_str).collect();
                        let actuel =
                            etat.qualites.iter().position(|valeur| *valeur == qualite).unwrap_or(0);
                        if let Some(rang) = style::segments(&mut colonnes[1], &noms, actuel) {
                            qualite = etat.qualites[rang];
                        }
                    });
                    ui.columns(2, |colonnes| {
                        colonnes[0].label(style::discret("Rotation"));
                        let rotations = festicam_telephones::Rotation::TOUTES;
                        let noms: Vec<String> = rotations
                            .iter()
                            .map(|valeur| format!("{}°", valeur.degres()))
                            .collect();
                        let noms: Vec<&str> = noms.iter().map(String::as_str).collect();
                        let actuel =
                            rotations.iter().position(|valeur| *valeur == rotation).unwrap_or(0);
                        if let Some(rang) = style::segments(&mut colonnes[0], &noms, actuel) {
                            rotation = rotations[rang];
                        }
                        colonnes[1].label(style::discret("Miroir"));
                        let actuel = usize::from(miroir);
                        if let Some(rang) =
                            style::segments(&mut colonnes[1], &["Non", "Oui"], actuel)
                        {
                            miroir = rang == 1;
                        }
                    });
                    let reglage = festicam_telephones::Reglage {
                        objectif: (objectif != etat.objectif).then_some(objectif),
                        qualite: (qualite != etat.qualite).then_some(qualite),
                        rotation: (rotation != etat.rotation).then_some(rotation),
                        miroir: (miroir != etat.miroir).then_some(miroir),
                    };
                    if reglage != festicam_telephones::Reglage::default() {
                        reglages.push((
                            telephone.id.clone(),
                            reglage,
                            objectif,
                            qualite,
                            rotation,
                            miroir,
                        ));
                    }
                }
                ui.add_space(8.0);
            }
            if let Some(avis) = &avis {
                ui.label(avis);
            }
        });
        if let Some(id) = demande {
            self.envoyer(Commande::MettreAJourTelephone(id));
        }
        for (id, reglage, objectif, qualite, rotation, miroir) in reglages {
            self.preferences.telephones.insert(
                id.clone(),
                crate::preferences::ReglagesTelephone { objectif, qualite, rotation, miroir },
            );
            self.envoyer(Commande::ReglerTelephone { id, reglage });
        }
        match reponse {
            Reponse::Rien => Some(Modale::Telephones),
            _ => None,
        }
    }

    fn camera(&mut self, ctx: &Context, id: String, mut nom: String) -> Option<Modale> {
        let titre = format!("Propriétés de « {nom} »");
        let identite = self.identite(&id);
        match cadre(ctx, &titre, 460.0, &["Annuler", "OK"], true, |ui| {
            champs_camera(ui, &id, &identite, &mut nom);
        }) {
            Reponse::Rien => return Some(Modale::Camera { id, nom }),
            Reponse::Bouton(1) => self.renommer_camera(&id, &nom),
            _ => {}
        }
        None
    }

    fn proprietes(&mut self, ctx: &Context, mut p: Box<Proprietes>) -> Option<Modale> {
        let element = self.element(p.element)?;
        let titre = format!("Propriétés de « {} »", self.nom_element(element));
        let camera = match &p.source {
            Source::Camera { identifiant, .. } => {
                Some((identifiant.clone(), self.identite(identifiant)))
            }
            _ => None,
        };
        let largeur = if p.fichiers.is_some() { 720.0 } else { 460.0 };
        match cadre(ctx, &titre, largeur, &["Annuler", "OK"], true, |ui| {
            if let Some((id, identite)) = &camera {
                champs_camera(ui, id, identite, &mut p.nom_camera);
            }
            let dossier = matches!(p.source, Source::Dossier(_));
            if dossier {
                ligne(ui, "Durée par défaut du modèle", |ui| secondes(ui, &mut p.duree_dossier));
                ligne(ui, "Durée du dossier", |ui| {
                    ui.checkbox(&mut p.duree_propre, "Durée propre");
                    if p.duree_propre {
                        secondes(ui, &mut p.duree);
                    } else {
                        p.duree = p.duree_dossier;
                        ui.label(style::discret("Durée par défaut du modèle"));
                    }
                });
            } else {
                ligne(ui, "Durée", |ui| secondes(ui, &mut p.duree));
            }
            champ_cadrage(ui, "cadrage", &mut p.cadrage);
            if let Source::Dossier(dossier) = &mut p.source {
                self.reglages_dossier_avec_apercu(ui, dossier, &mut p.fichiers);
            }
        }) {
            Reponse::Rien => return Some(Modale::Proprietes(p)),
            Reponse::Bouton(1) => {
                self.memoriser();
                if let Some((id, _)) = &camera {
                    self.renommer_camera(id, &p.nom_camera);
                }
                if matches!(p.source, Source::Dossier(_)) {
                    self.document.modele.duree_dossier = p.duree_dossier;
                }
                if let Some(element) = self.element_mut(p.element) {
                    element.duree = p.duree;
                    element.duree_propre = p.duree_propre;
                    element.cadrage = p.cadrage;
                    element.source = p.source;
                }
                self.document.modele.appliquer_duree_dossier();
            }
            _ => {}
        }
        None
    }

    fn confirmer_suppression(
        &mut self,
        ctx: &Context,
        texte: String,
        cible: Suppression,
    ) -> Option<Modale> {
        match cadre(ctx, "Confirmer la suppression", 440.0, &["Annuler", "Supprimer"], true, |ui| {
            ui.label(&texte);
        }) {
            Reponse::Rien => Some(Modale::ConfirmerSuppression { texte, cible }),
            Reponse::Bouton(1) => {
                match &cible {
                    Suppression::Timeline(id) => self.supprimer(*id),
                    Suppression::Fichier(_) | Suppression::Camera(_) => {
                        self.retirer_bibliotheque(cible);
                    }
                }
                None
            }
            _ => None,
        }
    }

    fn parametres(&mut self, ctx: &Context, mut p: Box<Parametres>) -> Option<Modale> {
        let ecoute = p.ecoute.is_some();
        if ecoute {
            p.ecouter(ctx, |source| self.nom_source(source));
        }
        let ecrans = |actuel: &Option<Ecran>| {
            let mut choix = vec![(None, "Automatique".to_string())];
            for (rang, ecran) in self.ecrans.iter().enumerate() {
                choix.push((Some(ecran.clone()), ecrans::libelle(&self.ecrans, rang)));
            }
            if let Some(absent) =
                actuel.as_ref().filter(|e| ecrans::trouver(&self.ecrans, e).is_none())
            {
                choix.push((Some(absent.clone()), format!("{} (débranché)", absent.nom)));
            }
            choix
        };
        // L'écran mémorisé n'a ni position ni rang : on le remplace par celui qui est branché.
        for ecran in [&mut p.copie.ecran_editeur, &mut p.copie.ecran_projecteur] {
            if let Some(rang) = ecran.as_ref().and_then(|e| ecrans::trouver(&self.ecrans, e)) {
                *ecran = Some(self.ecrans[rang].clone());
            }
        }
        let presentes = self.presentes();
        let mut cameras = vec![(None, "Aucune".to_string())];
        cameras.extend(self.preferences.cameras.iter().map(|(id, nom)| {
            let absente = if presentes.contains(id) { "" } else { " (débranchée)" };
            (Some(id.clone()), format!("{nom}{absente}"))
        }));
        let reponse = cadre(ctx, "Paramètres", 580.0, &["Annuler", "OK"], !ecoute, |ui| {
            let hauteur = ctx.content_rect().height() - 150.0;
            egui::ScrollArea::vertical().max_height(hauteur).show(ui, |ui| {
                let copie = &mut p.copie;
                ui.label(style::titre("Écrans et caméra"));
                ligne(ui, "Écran de l’éditeur", |ui| {
                    let choix = ecrans(&copie.ecran_editeur);
                    liste(ui, "ecran-editeur", &mut copie.ecran_editeur, &choix);
                });
                ligne(ui, "Écran du projecteur", |ui| {
                    let choix = ecrans(&copie.ecran_projecteur);
                    liste(ui, "ecran-projecteur", &mut copie.ecran_projecteur, &choix);
                });
                ligne(ui, "Caméra préférée", |ui| {
                    liste(ui, "camera", &mut copie.camera_preferee, &cameras);
                });
                trait_(ui);
                ui.label(style::titre("Transitions"));
                ligne(ui, "Transition par défaut", |ui| {
                    let choix = Transition::TOUTES.map(|t| (t, t.nom().to_string()));
                    liste(ui, "transition", &mut copie.transition, &choix);
                });
                ligne(ui, "Durée des transitions", |ui| {
                    let bornes = DUREE_TRANSITION_MIN..=DUREE_TRANSITION_MAX;
                    style::champ_secondes(ui, &mut copie.duree_transition, bornes);
                    ui.label(style::discret("secondes, sauf celles qui ont leur propre durée"));
                });
                trait_(ui);
                ui.label(style::titre("Mode manuel"));
                self.reglages_manuel(ui, &mut p);
            });
        });
        match reponse {
            Reponse::Rien => return Some(Modale::Parametres(p)),
            Reponse::Bouton(1) => {
                let Preferences {
                    ecran_editeur,
                    ecran_projecteur,
                    camera_preferee,
                    transition,
                    duree_transition,
                    raccourci_manuel,
                    touches,
                    ..
                } = p.copie;
                if let Some(ecran) = &ecran_editeur
                    && Some(&ecran.nom) != self.preferences.ecran_editeur.as_ref().map(|e| &e.nom)
                {
                    self.actions.push(Action::PlacerEditeur(ecran.clone()));
                }
                let preferences = &mut self.preferences;
                preferences.ecran_editeur = ecran_editeur;
                preferences.ecran_projecteur = ecran_projecteur;
                preferences.camera_preferee = camera_preferee;
                preferences.transition = transition;
                preferences.duree_transition = duree_transition;
                preferences.raccourci_manuel = raccourci_manuel;
                preferences.touches = touches;
            }
            _ => {}
        }
        None
    }

    fn reglages_manuel(&self, ui: &mut Ui, p: &mut Parametres) {
        ligne(ui, "Raccourci « Passage manuel »", |ui| {
            p.bouton_touche(ui, Cible::Manuel);
            if p.copie.raccourci_manuel.is_some() && style::bouton_fermer(ui).clicked() {
                p.copie.raccourci_manuel = None;
            }
        });
        aide(
            ui,
            "Pendant la diffusion, en manuel, la touche d’une source l’affiche au projecteur.",
        );
        let mut retirer = None;
        for rang in 0..p.copie.touches.len() {
            ui.push_id(rang, |ui| {
                ui.horizontal(|ui| {
                    p.bouton_touche(ui, Cible::Source(rang));
                    let depliee = p.ouverte.as_ref().is_some_and(|(r, _)| *r == rang);
                    let source = p.copie.touches[rang].source.clone();
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if style::bouton_fermer(ui).on_hover_text("Retirer").clicked() {
                            retirer = Some(rang);
                        }
                        if ui.selectable_label(depliee, "Réglages").clicked() {
                            let ouverture = (rang, Fichiers::lire(&source));
                            p.ouverte = (!depliee).then_some(ouverture);
                        }
                        self.choisir_source(ui, &mut p.copie.touches[rang].source);
                    });
                    if p.copie.touches[rang].source != source && depliee {
                        p.ouverte = Some((rang, Fichiers::lire(&p.copie.touches[rang].source)));
                    }
                });
                if let Some((_, fichiers)) = p.ouverte.as_mut().filter(|(r, _)| *r == rang) {
                    egui::Frame::new().fill(style::FOND).corner_radius(0).inner_margin(10).show(
                        ui,
                        |ui| {
                            let touche = &mut p.copie.touches[rang];
                            champ_cadrage(ui, "cadrage", &mut touche.cadrage);
                            if let Source::Dossier(dossier) = &mut touche.source {
                                reglages_dossier(ui, dossier, fichiers);
                            }
                        },
                    );
                }
            });
        }
        if let Some(rang) = retirer {
            p.copie.touches.remove(rang);
            p.ouverte = None;
            p.ecoute = None;
        }
        if let Some(refus) = &p.refus {
            ui.label(egui::RichText::new(refus).size(12.0).color(style::ALERTE));
        }
        let libres = self.sources_possibles();
        let nouvelle = libres
            .iter()
            .find(|s| !p.copie.touches.iter().any(|t| meme_media(&t.source, s)))
            .or(libres.first());
        match nouvelle {
            Some(source) => {
                if ui.button("Ajouter une touche").clicked() {
                    let source = source.clone();
                    let touche = Touche { raccourci: None, source, cadrage: Cadrage::default() };
                    p.copie.touches.push(touche);
                    p.refus = None;
                    p.ecoute = Some(Cible::Source(p.copie.touches.len() - 1));
                }
            }
            None => {
                aide(ui, "Importez une source ou branchez une caméra pour lui donner une touche.")
            }
        }
    }

    /// Caméras connues et sources de la bibliothèque, dans l'ordre des catégories.
    fn sources_possibles(&self) -> Vec<Source> {
        let cameras = self.preferences.cameras.iter();
        let mut sources: Vec<Source> = cameras
            .map(|(id, nom)| Source::Camera { identifiant: id.clone(), nom: nom.clone() })
            .chain(self.preferences.sources.iter().map(|chemin| bibliotheque::source(chemin)))
            .collect();
        sources.sort_by_key(|s| Groupe::TOUS.iter().position(|g| *g == groupe(s)));
        sources
    }

    pub(super) fn ouvrir_ajout_photomaton(&mut self) {
        let telephone =
            self.publication.telephones.first().map(|t| t.id.clone()).unwrap_or_default();
        let nom = self
            .publication
            .telephones
            .iter()
            .find(|t| t.id == telephone)
            .map(|t| t.nom.clone())
            .unwrap_or_else(|| "telephone".into());
        let dossiers = if telephone.is_empty() {
            crate::photomaton::DOSSIERS_TELEPHONE.iter().map(|d| (*d).to_string()).collect()
        } else {
            crate::photomaton::lister_dossiers_telephone(&telephone)
        };
        self.modale = Some(Modale::AjoutPhotomaton {
            telephone,
            dossier_telephone: crate::photomaton::DOSSIER_TELEPHONE_DEFAUT.into(),
            destination: crate::photomaton::destination_defaut(&nom),
            dossiers,
        });
    }

    fn ajout_photomaton(
        &mut self,
        ctx: &egui::Context,
        mut telephone: String,
        mut dossier_telephone: String,
        mut destination: PathBuf,
        mut dossiers: Vec<String>,
    ) -> Option<Modale> {
        let telephones = self.publication.telephones.clone();
        let mut parcourir = false;
        let mut demarrer = false;
        let reponse = cadre(
            ctx,
            "Ajouter un Photomaton",
            560.0,
            &["Annuler", "Démarrer"],
            true,
            |ui| {
                if telephones.is_empty() {
                    ui.label("Aucun téléphone USB branché.");
                }
                ligne(ui, "Téléphone USB", |ui| {
                    let actuel = telephones
                        .iter()
                        .find(|t| t.id == telephone)
                        .map(|t| format!("{} — branché", t.nom))
                        .unwrap_or_else(|| "Aucun".into());
                    ComboBox::from_id_salt("photomaton-tel")
                        .width(ui.available_width())
                        .selected_text(actuel)
                        .show_ui(ui, |ui| {
                            for t in &telephones {
                                if ui
                                    .selectable_value(
                                        &mut telephone,
                                        t.id.clone(),
                                        format!("{} — branché", t.nom),
                                    )
                                    .changed()
                                {
                                    dossiers = crate::photomaton::lister_dossiers_telephone(&t.id);
                                    destination = crate::photomaton::destination_defaut(&t.nom);
                                }
                            }
                        });
                });
                ligne(ui, "Dossier du téléphone", |ui| {
                    let choix: Vec<(String, String)> =
                        dossiers.iter().map(|d| (d.clone(), d.clone())).collect();
                    liste(ui, "photomaton-dossier", &mut dossier_telephone, &choix);
                });
                aide(
                    ui,
                    "DCIM/Camera est proposé par défaut. Un autre dossier du téléphone peut être choisi.",
                );
                ligne(ui, "Dossier sur l’ordinateur", |ui| {
                    ui.add(egui::Label::new(destination.display().to_string()).truncate());
                    if ui.button("Parcourir…").clicked() {
                        parcourir = true;
                    }
                });
                aide(
                    ui,
                    "Démarrer lance la surveillance en arrière-plan. Elle s’arrête avec Arrêter, ou si \
                 le téléphone est débranché. Le dossier de destination devient une source Photomaton \
                 du modèle.",
                );
            },
        );
        if parcourir {
            self.choisir_destination_photomaton();
        }
        if matches!(reponse, Reponse::Bouton(1)) {
            demarrer = true;
        }
        if demarrer && !telephone.is_empty() {
            let nom = telephones
                .iter()
                .find(|t| t.id == telephone)
                .map(|t| t.nom.clone())
                .unwrap_or_else(|| "Téléphone".into());
            let fiche = crate::photomaton::Fiche {
                id: format!("photomaton-{}", crate::modele::nouvel_identifiant()),
                telephone,
                nom,
                dossier_telephone,
                destination,
            };
            self.demarrer_photomaton(fiche);
            self.groupe = super::style::Groupe::Photomaton;
            return None;
        }
        matches!(reponse, Reponse::Rien).then_some(Modale::AjoutPhotomaton {
            telephone,
            dossier_telephone,
            destination,
            dossiers,
        })
    }

    fn photomaton(&mut self, ctx: &egui::Context, id: String) -> Option<Modale> {
        let fiche = self.preferences.photomatons.iter().find(|f| f.id == id).cloned()?;
        let etat = self.etat_photomaton(&id);
        let branche = self.publication.telephones.iter().any(|t| t.id == fiche.telephone);
        let mut arreter = false;
        let mut demarrer = false;
        let boutons = if etat.actif { ["Fermer", "Arrêter"] } else { ["Fermer", "Démarrer"] };
        let titre = format!("Photomaton · {}", fiche.nom);
        let reponse = cadre(ctx, &titre, 520.0, &boutons, true, |ui| {
            let etat_texte = if etat.actif {
                format!("Surveillance en arrière-plan · {} photos reçues", etat.recus)
            } else {
                "Surveillance arrêtée".into()
            };
            ligne(ui, "État", |ui| {
                ui.label(etat_texte);
            });
            ligne(ui, "Téléphone USB", |ui| {
                let suffixe = if branche { "branché" } else { "débranché" };
                ui.label(format!("{} — {suffixe}", fiche.nom));
            });
            ligne(ui, "Dossier du téléphone", |ui| {
                ui.label(&fiche.dossier_telephone);
            });
            ligne(ui, "Dossier sur l’ordinateur", |ui| {
                ui.label(fiche.destination.display().to_string());
            });
            aide(
                ui,
                "Si le téléphone est débranché, la surveillance s’arrête. La source Photomaton \
                 reste dans la bibliothèque.",
            );
        });
        if matches!(reponse, Reponse::Bouton(1)) {
            if etat.actif {
                arreter = true;
            } else {
                demarrer = true;
            }
        }
        if arreter {
            self.arreter_photomaton(&id);
            return None;
        }
        if demarrer {
            self.demarrer_photomaton(fiche);
            return None;
        }
        matches!(reponse, Reponse::Rien).then_some(Modale::Photomaton { id })
    }

    fn mise_a_jour(&mut self, ctx: &egui::Context) -> Option<Modale> {
        let etat = self.mise_a_jour.clone();
        let reponse = cadre(ctx, "Mise à jour", 520.0, &["Fermer"], true, |ui| {
            aide(
                ui,
                "Le bouton reste dans l’en-tête. Voici ses états. Le dépôt public viendra plus tard.",
            );
            rangee_etats_maj(
                ui,
                |ui| carte_etat_maj(ui, "À jour", "Mise à jour", "FestiCam est à jour.", false),
                |ui| {
                    carte_etat_maj(
                        ui,
                        "Disponible",
                        "Mise à jour disponible",
                        "Version 1.4 prête à installer.",
                        matches!(etat, crate::mise_a_jour::Etat::Disponible { .. }),
                    );
                },
            );
            rangee_etats_maj(
                ui,
                |ui| {
                    carte_etat_maj(
                        ui,
                        "Téléchargement",
                        "Téléchargement… 62 %",
                        "",
                        matches!(etat, crate::mise_a_jour::Etat::Telechargement { .. }),
                    );
                },
                |ui| {
                    carte_etat_maj(
                        ui,
                        "Prête",
                        "Redémarrer pour installer",
                        "",
                        matches!(etat, crate::mise_a_jour::Etat::Prete),
                    );
                },
            );
            ui.add_space(8.0);
            ui.label(etat.detail());
        });
        matches!(reponse, Reponse::Rien).then_some(Modale::MiseAJour)
    }

    fn choisir_source(&self, ui: &mut Ui, choisie: &mut Source) {
        let nom = |source: &Source| match source.chemin() {
            Some(chemin) => bibliotheque::nom_affiche(chemin, &self.preferences.sources),
            None => self.nom_source(source),
        };
        ComboBox::from_id_salt("source")
            .width(ui.available_width())
            .selected_text(nom(choisie))
            .truncate()
            .show_ui(ui, |ui| {
                let mut precedent = None;
                for source in self.sources_possibles() {
                    let groupe = groupe(&source);
                    if precedent.replace(groupe) != Some(groupe) {
                        ui.label(style::discret(groupe.nom()));
                    }
                    let actuelle = meme_media(choisie, &source);
                    if ui.selectable_label(actuelle, nom(&source)).clicked() && !actuelle {
                        *choisie = source;
                    }
                }
            });
    }
}

/// Même caméra ou même chemin, quels que soient les réglages.
fn meme_media(a: &Source, b: &Source) -> bool {
    match (a, b) {
        (Source::Camera { identifiant: a, .. }, Source::Camera { identifiant: b, .. }) => a == b,
        _ => a.chemin().is_some() && a.chemin() == b.chemin(),
    }
}

impl Parametres {
    fn raccourci(&mut self, cible: Cible) -> &mut Option<Raccourci> {
        match cible {
            Cible::Manuel => &mut self.copie.raccourci_manuel,
            Cible::Source(rang) => &mut self.copie.touches[rang].raccourci,
        }
    }

    fn bouton_touche(&mut self, ui: &mut Ui, cible: Cible) {
        let ecoute = self.ecoute == Some(cible);
        let texte = match self.raccourci(cible) {
            _ if ecoute => "Appuyez sur une touche…".to_string(),
            Some(raccourci) => raccourci.nom(),
            None => "Choisir une touche".to_string(),
        };
        let mut bouton = egui::Button::new(texte).min_size(vec2(170.0, 22.0));
        if ecoute {
            bouton = bouton.stroke(egui::Stroke::new(1.0, style::ACCENT));
        }
        if ui.add(bouton).clicked() {
            self.ecoute = (!ecoute).then_some(cible);
            self.refus = None;
        }
    }

    /// Retient la première touche appuyée. Échap abandonne.
    fn ecouter(&mut self, ctx: &Context, nom: impl Fn(&Source) -> String) {
        let Some(cible) = self.ecoute else { return };
        let appuis: Vec<Raccourci> = ctx.input_mut(|i| {
            let appuis = i.events.iter().filter_map(Raccourci::lire).collect();
            i.events.retain(|e| !matches!(e, egui::Event::Key { .. } | egui::Event::Text(_)));
            appuis
        });
        let Some(appui) = appuis.into_iter().next() else { return };
        self.ecoute = None;
        self.refus = None;
        if appui == Raccourci::nouveau(Key::Escape, egui::Modifiers::NONE) {
            return;
        }
        if appui.reserve() {
            self.refus = Some(format!("« {} » sert déjà à l’éditeur.", appui.nom()));
            return;
        }
        let prise =
            if cible != Cible::Manuel && self.copie.raccourci_manuel.as_ref() == Some(&appui) {
                Some("Passage manuel".to_string())
            } else {
                let autres = self.copie.touches.iter().enumerate();
                autres
                    .filter(|(rang, _)| cible != Cible::Source(*rang))
                    .find(|(_, t)| t.raccourci.as_ref() == Some(&appui))
                    .map(|(_, t)| nom(&t.source))
            };
        match prise {
            Some(prise) => {
                self.refus = Some(format!("« {} » est déjà prise par « {prise} ».", appui.nom()));
            }
            None => *self.raccourci(cible) = Some(appui),
        }
    }
}

fn detail_modele(chemin: &Path) -> String {
    let Ok(modele) = crate::modele::Modele::ouvrir(chemin) else {
        return "Modèle illisible".into();
    };
    let n = modele.elements.len();
    let elements = if n == 1 { "1 élément".into() } else { format!("{n} éléments") };
    let duree = style::horloge(modele.duree_totale());
    format!("{elements} · {duree} · {}", date_fichier(chemin))
}

fn date_fichier(chemin: &Path) -> String {
    let Ok(modifie) = std::fs::metadata(chemin).and_then(|m| m.modified()) else {
        return "date inconnue".into();
    };
    let Ok(ecart) = std::time::SystemTime::now().duration_since(modifie) else {
        return "modifié aujourd’hui".into();
    };
    match ecart.as_secs() / 86_400 {
        0 => "modifié aujourd’hui".into(),
        1 => "modifié hier".into(),
        jours => format!("modifié il y a {jours} jours"),
    }
}

/// Deux cartes d'état côte à côte, dans une rangée bornée.
/// `ui.columns` étend chaque colonne jusqu'au bas de la zone parente.
fn rangee_etats_maj(ui: &mut Ui, gauche: impl FnOnce(&mut Ui), droite: impl FnOnce(&mut Ui)) {
    ui.horizontal(|ui| {
        let espace = ui.spacing().item_spacing.x;
        let largeur = ((ui.available_width() - espace) / 2.0).max(1.0);
        ui.allocate_ui_with_layout(
            vec2(largeur, 120.0),
            Layout::top_down_justified(Align::Min),
            |ui| {
                ui.set_min_width(largeur);
                ui.set_max_width(largeur);
                gauche(ui);
            },
        );
        ui.allocate_ui_with_layout(
            vec2(largeur, 120.0),
            Layout::top_down_justified(Align::Min),
            |ui| {
                ui.set_min_width(largeur);
                ui.set_max_width(largeur);
                droite(ui);
            },
        );
    });
}

fn carte_etat_maj(ui: &mut Ui, titre: &str, bouton: &str, detail: &str, actif: bool) {
    egui::Frame::new()
        .fill(style::RELIEF)
        .stroke(egui::Stroke::new(1.0, if actif { style::ACCENT } else { style::TRAIT }))
        .corner_radius(0)
        .inner_margin(10)
        .show(ui, |ui| {
            ui.label(style::discret(titre));
            let bouton =
                if actif { style::bouton_principal(bouton) } else { egui::Button::new(bouton) };
            ui.add(bouton);
            if !detail.is_empty() {
                ui.label(style::discret(detail));
            }
        });
}

fn champs_camera(ui: &mut Ui, id: &str, identite: &str, nom: &mut String) {
    ligne(ui, "Identité matérielle", |ui| {
        ui.add(egui::Label::new(style::titre(identite)).truncate()).on_hover_text(id);
    });
    ligne(ui, "Nom", |ui| {
        ui.add(egui::TextEdit::singleline(nom).desired_width(f32::INFINITY));
    });
}

/// N'apparaît que si les caméras tardent à répondre.
fn verification_en_cours(ctx: &Context, verification: Verification) -> Option<Modale> {
    if verification.debut.elapsed() < Duration::from_millis(400) {
        return Some(Modale::Verification(verification));
    }
    let points = ".".repeat(1 + (Instant::now() - verification.debut).as_secs() as usize % 3);
    let reponse = cadre(ctx, "Préparation", 360.0, &["Annuler"], true, |ui| {
        ui.label(format!("Ouverture des caméras{points}"));
    });
    matches!(reponse, Reponse::Rien).then_some(Modale::Verification(verification))
}
