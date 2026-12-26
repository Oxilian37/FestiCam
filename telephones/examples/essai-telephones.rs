//! Programme d'essai : montre en direct chaque téléphone branché.
//!
//! `--compte-rendu FICHIER [--secondes N] [--telephones N]` fait le même essai sans fenêtre, écrit
//! un résumé en JSON et une capture PNG par téléphone, et échoue si un téléphone n'a rien envoyé.
//! `--parcours` change aussi les réglages de chaque téléphone et attend leur effet.
//! `--reprise` attend que chaque flux s'arrête puis reprenne : à lancer en fermant puis en rouvrant
//! l'application, ou en débranchant puis en rebranchant.
//! `--mettre-a-jour` envoie l'APK aux téléphones qui en ont besoin et ouvre l'écran d'installation.
#![cfg_attr(windows, windows_subsystem = "windows")]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::time::{Duration, Instant};

use eframe::egui;
use festicam_telephones::{
    Flux, Image, Objectif, Options, Qualite, Reglage, Rotation, Situation, Telephone, Telephones,
};

fn main() -> ExitCode {
    env_logger::init_from_env(
        env_logger::Env::default()
            .default_filter_or("festicam_telephones=info,essai_telephones=info"),
    );
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let valeur = |nom: &str| {
        arguments.iter().position(|a| a == nom).and_then(|i| arguments.get(i + 1)).cloned()
    };
    let nombre = |nom: &str, defaut| valeur(nom).and_then(|v| v.parse().ok()).unwrap_or(defaut);
    if let Some(fichier) = valeur("--compte-rendu") {
        let duree = Duration::from_secs(nombre("--secondes", 20));
        let present = |nom: &str| arguments.iter().any(|a| a == nom);
        let suites = Suites {
            parcours: present("--parcours"),
            reprise: present("--reprise"),
            mise_a_jour: present("--mettre-a-jour"),
        };
        return essayer(&PathBuf::from(fichier), duree, nombre("--telephones", 1) as usize, suites);
    }

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("FestiCam, essai des téléphones")
            .with_inner_size([960.0, 640.0]),
        ..Default::default()
    };
    let resultat = eframe::run_native(
        "festicam-essai-telephones",
        options,
        Box::new(|creation| Ok(Box::new(Fenetre::nouvelle(&creation.egui_ctx)))),
    );
    if let Err(erreur) = resultat {
        log::error!("{erreur}");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

fn conseil(telephone: &Telephone) -> &'static str {
    match telephone.situation {
        Situation::NonAutorise => {
            "Regardez l'écran du téléphone et touchez « Autoriser » à la question sur le débogage USB."
        }
        Situation::AccesRefuse => {
            "Linux bloque l'accès à ce téléphone. Débranchez-le puis rebranchez-le ; si rien ne \
             change, redémarrez l'ordinateur."
        }
        Situation::HorsLigne => "Le téléphone ne répond pas. Débranchez-le puis rebranchez-le.",
        Situation::ApplicationFermee => "Ouvrez FestiCam Caméra sur le téléphone.",
        Situation::Occupe => "Un autre programme utilise déjà ce téléphone.",
        Situation::Incompatible => {
            "Le téléphone et l'ordinateur n'ont pas la même version : installez la dernière des deux côtés."
        }
        Situation::Relie => match telephone.etat.as_ref().and_then(|e| e.erreur.as_deref()) {
            Some("permission") => "Autorisez l'appareil photo sur le téléphone.",
            Some("occupee") => "Une autre application du téléphone utilise l'appareil photo.",
            Some("absente") => "Aucun appareil photo trouvé sur ce téléphone.",
            Some(_) => "L'appareil photo du téléphone ne répond pas.",
            None => "Relié, en attente de l'image…",
        },
    }
}

/// Images par seconde, recalculées chaque seconde.
struct Cadence {
    depuis: Instant,
    premier: u64,
    valeur: f32,
}

impl Cadence {
    fn nouvelle() -> Self {
        Self { depuis: Instant::now(), premier: 0, valeur: 0.0 }
    }

    fn compter(&mut self, numero: u64) -> f32 {
        let ecoule = self.depuis.elapsed().as_secs_f32();
        if ecoule >= 1.0 {
            self.valeur = numero.saturating_sub(self.premier) as f32 / ecoule;
            self.premier = numero;
            self.depuis = Instant::now();
        }
        self.valeur
    }
}

struct Vue {
    flux: Flux,
    texture: Option<(u64, egui::TextureHandle)>,
    cadence: Cadence,
}

struct Fenetre {
    telephones: Telephones,
    vues: BTreeMap<String, Vue>,
}

impl Fenetre {
    fn nouvelle(contexte: &egui::Context) -> Self {
        let contexte = contexte.clone();
        let reveil = Arc::new(move || contexte.request_repaint());
        // La fenêtre relit la liste à chaque dessin : les événements ne lui servent pas.
        let (telephones, _) =
            Telephones::demarrer(Options { reveil: Some(reveil), ..Default::default() });
        Self { telephones, vues: BTreeMap::new() }
    }

    fn montrer(&mut self, ui: &mut egui::Ui, telephone: &Telephone) {
        let vue = self.vues.entry(telephone.id.clone()).or_insert_with(|| Vue {
            flux: self.telephones.ouvrir(&telephone.id),
            texture: None,
            cadence: Cadence::nouvelle(),
        });
        ui.heading(&telephone.nom);
        proposer_mise_a_jour(ui, &self.telephones, telephone);
        regler(ui, &self.telephones, telephone);
        let Some(image) = vue.flux.image() else {
            vue.texture = None;
            ui.label(conseil(telephone));
            return;
        };
        if vue.texture.as_ref().is_none_or(|(numero, _)| *numero != image.numero) {
            let taille = [image.pixels.largeur as usize, image.pixels.hauteur as usize];
            let pixels = egui::ColorImage::from_rgba_unmultiplied(taille, &image.pixels.rvba);
            match &mut vue.texture {
                Some((numero, texture)) => {
                    texture.set(pixels, egui::TextureOptions::LINEAR);
                    *numero = image.numero;
                }
                None => {
                    let texture =
                        ui.ctx().load_texture(&telephone.id, pixels, egui::TextureOptions::LINEAR);
                    vue.texture = Some((image.numero, texture));
                }
            }
        }
        ui.label(resume(telephone, &image, vue.cadence.compter(image.numero)));
        if let Some((_, texture)) = &vue.texture {
            ui.add(egui::Image::new(texture).max_size(ui.available_size()).shrink_to_fit());
        }
    }
}

fn proposer_mise_a_jour(ui: &mut egui::Ui, telephones: &Telephones, telephone: &Telephone) {
    if !telephone.mise_a_jour {
        return;
    }
    ui.horizontal(|ui| {
        ui.label("Une nouvelle version de FestiCam Caméra est disponible.");
        if ui.button("Mettre à jour").clicked()
            && let Err(erreur) = telephones.mettre_a_jour(&telephone.id)
        {
            log::error!("{} : {erreur}", telephone.nom);
        }
    });
    ui.label("Confirmez l'installation sur le téléphone.");
}

fn regler(ui: &mut egui::Ui, telephones: &Telephones, telephone: &Telephone) {
    let Some(etat) = &telephone.etat else { return };
    let (mut objectif, mut qualite) = (etat.objectif, etat.qualite);
    let (mut rotation, mut miroir) = (etat.rotation, etat.miroir);
    ui.horizontal_wrapped(|ui| {
        for (valeur, nom) in [(Objectif::Arriere, "Arrière"), (Objectif::Avant, "Avant")] {
            if etat.objectifs.contains(&valeur) {
                ui.selectable_value(&mut objectif, valeur, nom);
            }
        }
        ui.separator();
        for valeur in &etat.qualites {
            ui.selectable_value(&mut qualite, *valeur, valeur.to_string());
        }
        ui.separator();
        ui.label("Rotation");
        for valeur in Rotation::TOUTES {
            ui.selectable_value(&mut rotation, valeur, format!("{}°", valeur.degres()));
        }
        ui.separator();
        ui.checkbox(&mut miroir, "Miroir");
    });
    let reglage = Reglage {
        objectif: (objectif != etat.objectif).then_some(objectif),
        qualite: (qualite != etat.qualite).then_some(qualite),
        rotation: (rotation != etat.rotation).then_some(rotation),
        miroir: (miroir != etat.miroir).then_some(miroir),
    };
    if reglage != Reglage::default() {
        let _ = telephones.regler(&telephone.id, reglage);
    }
}

fn resume(telephone: &Telephone, image: &Image, cadence: f32) -> String {
    let mut texte = format!(
        "{} × {}, {cadence:.0} images par seconde",
        image.pixels.largeur, image.pixels.hauteur
    );
    if let Some(retard) = image.retard {
        texte += &format!(", retard {} ms", retard.as_millis());
    }
    let video = telephone.etat.as_ref().and_then(|e| e.video.as_ref());
    if let Some(video) = video {
        texte += &format!(", {}", video.codec);
        if video.reduite {
            texte += ", qualité réduite par le téléphone";
        }
    }
    if let Some(presentation) = &telephone.presentation {
        texte += &format!(
            "\n{} {}, Android niveau {}, application {}",
            presentation.fabricant,
            presentation.modele,
            presentation.android,
            presentation.application
        );
    }
    texte
}

impl eframe::App for Fenetre {
    fn ui(&mut self, ui: &mut egui::Ui, _: &mut eframe::Frame) {
        let telephones = self.telephones.liste();
        self.vues.retain(|id, _| telephones.iter().any(|t| t.id == *id));
        egui::CentralPanel::default().show(ui, |ui| {
            if let Some(probleme) = self.telephones.probleme() {
                ui.heading("Impossible de chercher les téléphones");
                ui.label(probleme);
                return;
            }
            if telephones.is_empty() {
                ui.heading("Aucun téléphone");
                ui.label("1. Activez le débogage USB sur le téléphone.");
                ui.label("2. Branchez-le à cet ordinateur avec un câble USB.");
                ui.label("3. Ouvrez FestiCam Caméra sur le téléphone.");
                return;
            }
            ui.columns(telephones.len(), |colonnes| {
                for (colonne, telephone) in colonnes.iter_mut().zip(&telephones) {
                    self.montrer(colonne, telephone);
                }
            });
        });
        // Les images et les branchements réveillent la fenêtre ; ceci ne rafraîchit que la cadence.
        ui.ctx().request_repaint_after(Duration::from_secs(1));
    }
}

struct Suites {
    parcours: bool,
    reprise: bool,
    mise_a_jour: bool,
}

/// Attend une condition au plus 30 secondes et renvoie ce qu'il en est.
fn attendre(condition: impl Fn() -> bool) -> bool {
    let debut = Instant::now();
    while !condition() {
        if debut.elapsed() > Duration::from_secs(30) {
            return false;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    true
}

/// Change chaque réglage, vérifie que le téléphone l'annonce et continue de filmer en largeur, et
/// garde une image de chaque étape à côté de `capture`.
fn parcourir(telephones: &Telephones, flux: &Flux, capture: &Path) -> Vec<(String, bool)> {
    let etat = || telephones.liste().into_iter().find(|t| t.id == flux.id()).and_then(|t| t.etat);
    let depart = Reglage {
        objectif: Some(Objectif::Arriere),
        qualite: Some(Qualite::P720),
        rotation: Some(Rotation::R0),
        miroir: Some(false),
    };
    let objectif = |o| Reglage { objectif: Some(o), ..Default::default() };
    let qualite = |q| Reglage { qualite: Some(q), ..Default::default() };
    let rotation = |r| Reglage { rotation: Some(r), ..Default::default() };
    let miroir = |m| Reglage { miroir: Some(m), ..Default::default() };
    let mut etapes = vec![
        ("depart", depart),
        ("432p", qualite(Qualite::P432)),
        ("rotation-90", rotation(Rotation::R90)),
        ("rotation-180", rotation(Rotation::R180)),
        ("rotation-270", rotation(Rotation::R270)),
        ("rotation-0", rotation(Rotation::R0)),
        ("miroir", miroir(true)),
        ("sans-miroir", miroir(false)),
        ("avant", Reglage { objectif: Some(Objectif::Avant), ..depart }),
        ("avant-miroir", miroir(true)),
        ("avant-sans-miroir", miroir(false)),
        ("arriere", objectif(Objectif::Arriere)),
    ];
    if etat().is_some_and(|e| e.qualites.contains(&Qualite::P1080)) {
        etapes.push(("1080p", qualite(Qualite::P1080)));
    }
    etapes.push(("fin", depart));

    let mut resultats = Vec::new();
    for (nom, reglage) in etapes {
        let demande = telephones.regler(flux.id(), reglage).is_ok();
        let annonce = attendre(|| {
            etat().is_some_and(|e| {
                reglage.objectif.is_none_or(|o| o == e.objectif)
                    && reglage.qualite.is_none_or(|q| q == e.qualite)
                    && reglage.rotation.is_none_or(|r| r == e.rotation)
                    && reglage.miroir.is_none_or(|m| m == e.miroir)
                    && e.video.is_some_and(|v| v.hauteur <= e.qualite.hauteur())
            })
        });
        // Quelques images de plus : les premières peuvent dater d'avant le changement.
        let avant = flux.image().map_or(0, |i| i.numero);
        let filme = attendre(|| flux.image().is_some_and(|i| i.numero > avant + 5));
        let image = flux.image();
        let en_largeur = image.as_ref().is_some_and(|i| i.pixels.largeur > i.pixels.hauteur);
        if let Some(image) = image
            && let Err(erreur) = enregistrer(&capture.with_extension(format!("{nom}.png")), &image)
        {
            log::error!("{nom} : {erreur}");
        }
        log::info!(
            "{nom} : demande {demande}, annonce {annonce}, images {filme}, en largeur {en_largeur}"
        );
        resultats.push((nom.to_owned(), demande && annonce && filme && en_largeur));
    }
    resultats
}

struct Mesure {
    flux: Flux,
    images: u64,
    premiere: Option<Instant>,
    derniere: Option<Arc<Image>>,
}

/// Essai sans fenêtre, pour les vérifications automatiques.
fn essayer(fichier: &Path, duree: Duration, attendus: usize, suites: Suites) -> ExitCode {
    let (telephones, evenements) = Telephones::demarrer(Options::default());
    let debut = Instant::now();
    let mut mesures: BTreeMap<String, Mesure> = BTreeMap::new();
    let mut journal = Vec::new();
    while debut.elapsed() < duree {
        std::thread::sleep(Duration::from_millis(5));
        for evenement in evenements.try_iter() {
            log::info!("{evenement:?}");
            journal.push(format!("{:.1} s : {evenement:?}", debut.elapsed().as_secs_f32()));
        }
        for telephone in telephones.liste() {
            if telephone.situation != Situation::Relie {
                continue;
            }
            let mesure = mesures.entry(telephone.id.clone()).or_insert_with(|| Mesure {
                flux: telephones.ouvrir(&telephone.id),
                images: 0,
                premiere: None,
                derniere: None,
            });
            if let Some(image) = mesure.flux.image()
                && mesure.derniere.as_ref().is_none_or(|d| d.numero != image.numero)
            {
                mesure.images += 1;
                mesure.premiere.get_or_insert_with(Instant::now);
                mesure.derniere = Some(image);
            }
        }
    }

    let mut suivis: BTreeMap<String, Vec<(String, bool)>> = BTreeMap::new();
    if suites.mise_a_jour {
        for telephone in telephones.liste() {
            if telephone.mise_a_jour {
                let ok = telephones.mettre_a_jour(&telephone.id).is_ok();
                suivis.entry(telephone.id).or_default().push(("mise-a-jour".into(), ok));
            }
        }
    }
    if suites.parcours {
        for (rang, (id, mesure)) in mesures.iter().enumerate() {
            let capture = fichier.with_extension(format!("{}.png", rang + 1));
            let resultats = parcourir(&telephones, &mesure.flux, &capture);
            suivis.entry(id.clone()).or_default().extend(resultats);
        }
    }
    if suites.reprise {
        for (etape, presente) in [("arrêt", false), ("reprise", true)] {
            for (id, mesure) in &mesures {
                log::info!("{id} : en attente, {etape}");
                let vu = attendre(|| mesure.flux.image().is_some() == presente);
                suivis.entry(id.clone()).or_default().push((etape.into(), vu));
            }
        }
    }

    let liste = telephones.liste();
    let mut resumes = Vec::new();
    for (rang, (id, mesure)) in mesures.iter().enumerate() {
        let Some(image) = &mesure.derniere else { continue };
        let capture = fichier.with_extension(format!("{}.png", rang + 1));
        if let Err(erreur) = enregistrer(&capture, image) {
            log::error!("{} : {erreur}", capture.display());
        }
        let ecoule = mesure.premiere.map_or(0.0, |p| p.elapsed().as_secs_f32());
        resumes.push(serde_json::json!({
            "id": id,
            "images": mesure.images,
            "images_par_seconde": mesure.images as f32 / ecoule.max(0.001),
            "largeur": image.pixels.largeur,
            "hauteur": image.pixels.hauteur,
            "retard_ms": image.retard.map(|r| r.as_millis() as u64),
            "telephone": liste.iter().find(|t| t.id == *id).map(|t| serde_json::json!({
                "nom": t.nom, "presentation": t.presentation, "etat": t.etat,
                "version_application": t.version_application, "mise_a_jour": t.mise_a_jour,
            })),
            "capture": capture,
            "suites": suivis.get(id),
        }));
    }
    let suites_reussies = suivis.values().flatten().all(|(_, reussie)| *reussie);
    let reussi = resumes.len() >= attendus && suites_reussies;
    let rapport = serde_json::json!({
        "reussi": reussi,
        "probleme": telephones.probleme(),
        "telephones": resumes,
        "journal": journal,
    });
    let texte = serde_json::to_string_pretty(&rapport).unwrap();
    println!("{texte}");
    if let Err(erreur) = std::fs::write(fichier, texte) {
        log::error!("{} : {erreur}", fichier.display());
        return ExitCode::FAILURE;
    }
    if reussi { ExitCode::SUCCESS } else { ExitCode::FAILURE }
}

fn enregistrer(chemin: &Path, image: &Image) -> Result<(), Box<dyn std::error::Error>> {
    let fichier = std::io::BufWriter::new(std::fs::File::create(chemin)?);
    let mut png = png::Encoder::new(fichier, image.pixels.largeur, image.pixels.hauteur);
    png.set_color(png::ColorType::Rgba);
    png.set_depth(png::BitDepth::Eight);
    png.write_header()?.write_image_data(&image.pixels.rvba)?;
    Ok(())
}
