//! Bibliothèque : catégories à gauche, vignettes à droite.

use std::path::PathBuf;

use egui::{Align2, CursorIcon, Sense, Stroke, StrokeKind, Ui, vec2};

use super::style::{self, Groupe};
use super::{Images, Interface, Modale};
use crate::bibliotheque::{self, Vignette};
use crate::modele::Source;

const HAUTEUR_IMAGE: f32 = 66.0;
const HAUTEUR: f32 = HAUTEUR_IMAGE + 20.0;

/// Ce que l'on fait glisser vers la timeline.
#[derive(Clone)]
pub enum Glisse {
    Source(Source),
    Element(u64),
}

struct Tuile {
    nom: String,
    detail: String,
    survol: String,
    source: Source,
    texture: Option<super::Image>,
    illisible: bool,
}

impl Interface {
    pub(super) fn sources(&mut self, ui: &mut Ui, images: &Images) {
        egui::Panel::left("categories")
            .exact_size(96.0)
            .resizable(false)
            .frame(egui::Frame::new().inner_margin(egui::Margin::symmetric(0, 8)))
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.horizontal(|ui| {
                    ui.add_space(8.0);
                    ui.label(style::titre("Médias"));
                });
                ui.add_space(4.0);
                for groupe in Groupe::TOUS {
                    let choisi = self.groupe == groupe;
                    let texte = egui::RichText::new(groupe.nom()).size(12.5);
                    let texte = if choisi { texte.font(style::gras(12.5)) } else { texte };
                    let fond = if choisi { style::REMPLI } else { egui::Color32::TRANSPARENT };
                    // La sélection prend toute la largeur de la colonne, coins carrés.
                    let bouton = egui::Button::new(texte)
                        .fill(fond)
                        .stroke(Stroke::NONE)
                        .corner_radius(0.0)
                        .min_size(vec2(ui.available_width(), 26.0));
                    if ui.add(bouton).clicked() {
                        self.groupe = groupe;
                    }
                }
            });
        egui::CentralPanel::default()
            .frame(egui::Frame::new().inner_margin(8.0))
            .show(ui, |ui| self.grille(ui, images));
    }

    fn grille(&mut self, ui: &mut Ui, images: &Images) {
        ui.horizontal(|ui| {
            if self.groupe == Groupe::Cameras && ui.button("Webcam téléphone").clicked() {
                self.modale = Some(Modale::Telephones);
            }
            ui.add(
                egui::TextEdit::singleline(&mut self.recherche)
                    .hint_text("Rechercher")
                    .desired_width(f32::INFINITY),
            );
        });
        let tuiles = self.tuiles(images);
        ui.horizontal(|ui| {
            ui.label(style::titre(self.groupe.nom()));
            ui.label(style::discret(tuiles.len().to_string()));
            if !tuiles.is_empty() && !self.verrouille() {
                ui.label(style::discret("Glisser une vignette vers la timeline"));
            }
        });
        if tuiles.is_empty() && !self.recherche.trim().is_empty() {
            ui.add_space(12.0);
            ui.label(style::discret("Aucun résultat."));
        }
        let largeur = ui.available_width() - 10.0;
        let colonnes = ((largeur / 150.0) as usize).max(3);
        let cote = (largeur - 8.0 * (colonnes - 1) as f32) / colonnes as f32;
        let rangees = (tuiles.len() + 1).div_ceil(colonnes);
        let mut tuiles = tuiles.into_iter().map(Some).collect::<Vec<_>>();
        tuiles.push(None);
        egui::ScrollArea::vertical().auto_shrink(false).id_salt(self.groupe.nom()).show_rows(
            ui,
            HAUTEUR,
            rangees,
            |ui, visibles| {
                for rangee in visibles {
                    ui.horizontal(|ui| {
                        for tuile in tuiles.iter_mut().skip(rangee * colonnes).take(colonnes) {
                            match tuile.take() {
                                Some(tuile) => self.tuile(ui, tuile, cote),
                                None => self.tuile_ajout(ui, cote),
                            }
                        }
                    });
                }
            },
        );
    }

    /// Tuile vide avec un « + » : ajoute une caméra, ou importe dans les autres catégories.
    fn tuile_ajout(&mut self, ui: &mut Ui, cote: f32) {
        let (cadre, reponse) = ui.allocate_exact_size(vec2(cote, HAUTEUR), Sense::click());
        let mut boite = cadre;
        boite.set_height(HAUTEUR_IMAGE);
        let peintre = ui.painter_at(cadre.expand(1.0));
        peintre.rect_filled(boite, 0.0, style::REMPLI);
        let bord = if reponse.hovered() { style::ACCENT } else { style::TRAIT };
        peintre.rect_stroke(boite, 0.0, Stroke::new(1.0, bord), StrokeKind::Inside);
        peintre.text(boite.center(), Align2::CENTER_CENTER, "+", style::normal(28.0), style::TEXTE);
        if reponse.clicked() {
            match self.groupe {
                Groupe::Cameras => self.modale = Some(Modale::AjoutCamera { choisie: None }),
                Groupe::Photomaton => self.ouvrir_ajout_photomaton(),
                _ => self.importer(),
            }
        }
        let survol = match self.groupe {
            Groupe::Cameras => "Choisir une caméra trouvée",
            Groupe::Photomaton => "Ajouter un Photomaton",
            _ => "Importer",
        };
        reponse.on_hover_text(survol);
    }

    fn tuiles(&mut self, images: &Images) -> Vec<Tuile> {
        let filtre = self.recherche.trim().to_lowercase();
        let mut tuiles: Vec<Tuile> = if self.groupe == Groupe::Cameras {
            self.publication
                .cameras
                .iter()
                .filter(|camera| self.preferences.camera_ajoutee(&camera.id))
                .map(|camera| {
                    let nom = self.preferences.nom_camera(&camera.id).unwrap_or("Caméra");
                    let detail = match self.publication.etats.get(&camera.id) {
                        Some(crate::cameras::Etat::Active) => "Live".to_string(),
                        Some(crate::cameras::Etat::Indisponible(raison)) => raison.clone(),
                        _ => "Ouverture…".to_string(),
                    };
                    Tuile {
                        nom: nom.to_string(),
                        detail,
                        survol: camera.nom_systeme.clone(),
                        source: Source::Camera {
                            identifiant: camera.id.clone(),
                            nom: nom.to_string(),
                        },
                        texture: images.cameras.get(&camera.id).copied(),
                        illisible: false,
                    }
                })
                .collect()
        } else if self.groupe == Groupe::Photomaton {
            self.preferences
                .photomatons
                .iter()
                .map(|fiche| {
                    let etat = self.etat_photomaton(&fiche.id);
                    let detail = if etat.actif { "Surveillance".into() } else { "Arrêté".into() };
                    Tuile {
                        nom: fiche.nom.clone(),
                        detail,
                        survol: fiche.destination.display().to_string(),
                        source: bibliotheque::source(&fiche.destination),
                        texture: None,
                        illisible: false,
                    }
                })
                .collect()
        } else {
            let sources: &[PathBuf] = &self.preferences.sources;
            sources
                .iter()
                .filter(|chemin| self.photomaton_de(chemin).is_none())
                .map(|chemin| (chemin, bibliotheque::source(chemin)))
                .filter(|(_, source)| groupe(source) == self.groupe)
                .map(|(chemin, source)| Tuile {
                    nom: bibliotheque::nom_affiche(chemin, sources),
                    detail: String::new(),
                    survol: chemin.display().to_string(),
                    source,
                    texture: None,
                    illisible: false,
                })
                .collect()
        };
        tuiles.retain(|tuile| tuile.nom.to_lowercase().contains(&filtre));
        tuiles
    }

    /// Texture, détail et lisibilité d'un fichier ou d'un dossier, une fois sa vignette prête.
    pub(super) fn vignette(
        &mut self,
        chemin: &std::path::Path,
    ) -> (Option<super::Image>, String, bool) {
        match self.vignettes.demander(chemin) {
            Vignette::EnCours => (None, "…".into(), false),
            Vignette::Illisible if !chemin.exists() => (None, "Introuvable".into(), true),
            Vignette::Illisible => (None, "Illisible".into(), true),
            Vignette::Prete { texture, duree, fichiers, .. } => {
                let detail = match (duree, fichiers) {
                    (Some(duree), _) => style::horloge(duree.round()),
                    (_, Some(0)) => "Vide".into(),
                    (_, Some(1)) => "1 fichier".into(),
                    (_, Some(n)) => format!("{n} fichiers"),
                    _ => "Image".into(),
                };
                let image = texture
                    .as_ref()
                    .map(|t| super::Image { texture: t.id(), taille: t.resolution_vec2() });
                (image, detail, false)
            }
        }
    }

    fn tuile(&mut self, ui: &mut Ui, mut tuile: Tuile, cote: f32) {
        if let Some(chemin) = tuile.source.chemin().map(std::path::Path::to_path_buf) {
            (tuile.texture, tuile.detail, tuile.illisible) = self.vignette(&chemin);
        }
        let (cadre, reponse) = ui.allocate_exact_size(vec2(cote, HAUTEUR), Sense::click_and_drag());
        let deplacable = !self.verrouille();
        if reponse.dragged() && deplacable {
            reponse.dnd_set_drag_payload(Glisse::Source(tuile.source.clone()));
            ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
        } else if reponse.hovered() && deplacable {
            ui.ctx().set_cursor_icon(CursorIcon::Grab);
        }
        let mut boite = cadre;
        boite.set_height(HAUTEUR_IMAGE);
        let peintre = ui.painter_at(cadre.expand(1.0));
        peintre.rect_filled(boite, 0.0, style::REMPLI);
        match tuile.texture {
            Some(image) => {
                peintre.rect_filled(boite, 0.0, egui::Color32::BLACK);
                style::image_entiere(&peintre, image.texture, image.taille, boite.shrink(1.0));
            }
            None => {
                style::pictogramme(&peintre, groupe(&tuile.source), boite.center(), 1.0);
            }
        }
        let actif = reponse.hovered() || reponse.dragged();
        let bord = if actif { style::ACCENT } else { style::TRAIT };
        peintre.rect_stroke(boite, 0.0, Stroke::new(1.0, bord), StrokeKind::Inside);
        let couleur = if tuile.illisible { style::ALERTE } else { style::TEXTE_2 };
        etiquette(&peintre, boite.right_bottom() - vec2(4.0, 4.0), &tuile.detail, couleur);
        style::texte_coupe(
            &peintre,
            boite.left_bottom() + vec2(1.0, 4.0),
            &tuile.nom,
            style::normal(11.5),
            style::TEXTE,
            cote,
        );
        if reponse.double_clicked() {
            match &tuile.source {
                Source::Camera { identifiant, .. } => self.ouvrir_camera(identifiant.clone()),
                source => {
                    if let Some(chemin) = source.chemin()
                        && let Some(fiche) = self.photomaton_de(chemin)
                    {
                        self.modale = Some(Modale::Photomaton { id: fiche.id.clone() });
                    } else {
                        self.ouvrir_source_bibliotheque(source.clone());
                    }
                }
            }
        }
        reponse.context_menu(|ui| {
            match &tuile.source {
                Source::Camera { identifiant, .. } => {
                    if ui.button("Propriétés").clicked() {
                        self.ouvrir_camera(identifiant.clone());
                    }
                }
                source => {
                    if ui.button("Propriétés").clicked() {
                        self.ouvrir_source_bibliotheque(source.clone());
                    }
                    if let Some(chemin) = source.chemin()
                        && let Some(fiche) = self.photomaton_de(chemin)
                        && ui.button("Surveillance").clicked()
                    {
                        self.modale = Some(Modale::Photomaton { id: fiche.id.clone() });
                    }
                }
            }
            if ui.button("Retirer de la bibliothèque").clicked() {
                self.demander_suppression_bibliotheque(&tuile.source);
            }
        });
        reponse.on_hover_text(tuile.survol);
    }

    pub(super) fn ouvrir_camera(&mut self, id: String) {
        let nom = self.preferences.nom_camera(&id).unwrap_or_default().to_string();
        self.modale = Some(Modale::Camera { id, nom });
    }

    /// Ouvre les réglages de la première occurrence sur la timeline, sinon l'ajoute puis les ouvre.
    fn ouvrir_source_bibliotheque(&mut self, source: Source) {
        if self.verrouille() {
            return;
        }
        if let Some(id) = self.document.modele.elements.iter().find_map(|element| {
            let meme = match (&element.source, &source) {
                (Source::Camera { identifiant: a, .. }, Source::Camera { identifiant: b, .. }) => {
                    a == b
                }
                _ => {
                    element.source.chemin().is_some() && element.source.chemin() == source.chemin()
                }
            };
            meme.then_some(element.id)
        }) {
            self.selection = Some(id);
            self.ouvrir_proprietes(id);
            return;
        }
        self.inserer(source, self.document.modele.elements.len());
        if let Some(id) = self.selection {
            self.ouvrir_proprietes(id);
        }
    }
}

pub fn groupe(source: &Source) -> Groupe {
    match source {
        Source::Camera { .. } => Groupe::Cameras,
        Source::Image { .. } => Groupe::Images,
        Source::Video { .. } => Groupe::Videos,
        Source::Dossier(_) => Groupe::Dossiers,
    }
}

fn etiquette(peintre: &egui::Painter, coin: egui::Pos2, texte: &str, couleur: egui::Color32) {
    if texte.is_empty() {
        return;
    }
    let mise = peintre.layout_no_wrap(texte.into(), style::normal(10.0), couleur);
    let fond = Align2::RIGHT_BOTTOM.anchor_size(coin, mise.size() + vec2(8.0, 3.0));
    peintre.rect_filled(fond, 0.0, style::CADRE);
    peintre.galley(fond.min + vec2(4.0, 1.5), mise, couleur);
}
